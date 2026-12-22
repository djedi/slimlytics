//! Core Web Vitals (issue #154): collector allowlist, p75 summaries with an insufficient-sample
//! floor, and the authenticated report. Fixtures are synthetic; secrets are generated per run.
//! Database tests require TEST_DATABASE_URL pointing to a disposable PostgreSQL database.
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{
    app,
    privacy::sanitize_auto_event_properties,
    web_vitals::{rating, summary, MIN_SAMPLES, WEB_VITAL_EVENT},
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

#[test]
fn collector_keeps_only_metric_and_bounded_value() {
    let secret = random_secret();
    let cleaned = sanitize_auto_event_properties(
        WEB_VITAL_EVENT,
        json!({"metric":"LCP","value":2480.5,"element":format!("#{secret}"),"url":secret}),
    );
    assert_eq!(cleaned, json!({"metric":"LCP","value":2480.5}));
    assert!(!cleaned.to_string().contains(&secret));
    assert_eq!(
        sanitize_auto_event_properties(WEB_VITAL_EVENT, json!({"metric":"CLS","value":0.12345})),
        json!({"metric":"CLS","value":0.1235})
    );
}

#[test]
fn collector_drops_invalid_vitals_entirely() {
    for bad in [
        json!({"metric":"FID","value":10}),
        json!({"metric":"LCP"}),
        json!({"value":10}),
        json!({"metric":"LCP","value":-1}),
        json!({"metric":"LCP","value":"1200"}),
        json!({"metric":"INP","value":600_001}),
        json!({"metric":"CLS","value":101}),
        json!("not-an-object"),
    ] {
        assert_eq!(
            sanitize_auto_event_properties(WEB_VITAL_EVENT, bad.clone()),
            json!({}),
            "{bad}"
        );
    }
}

#[test]
fn report_requires_analytics_not_sites_scope() {
    use slimlytics_backend::agent::{required_scope, ANALYTICS_READ, SITES_READ};
    let path = format!("/api/sites/{}/web-vitals", Uuid::new_v4());
    let required = required_scope("GET", &path);
    assert!(![SITES_READ].contains(&required));
    assert!([ANALYTICS_READ].contains(&required));
}

#[test]
fn ratings_use_unrounded_percentiles() {
    for (metric, raw, display, expected) in [
        ("INP", 200.25, 200.0, "needs-improvement"),
        ("INP", 500.25, 500.0, "poor"),
        ("LCP", 2500.25, 2500.0, "needs-improvement"),
        ("CLS", 0.250025, 0.25, "poor"),
    ] {
        let result = summary(metric, MIN_SAMPLES, Some(raw));
        assert_eq!(result["p75"], display);
        assert_eq!(result["rating"], expected);
    }
}

#[test]
fn ratings_follow_core_web_vitals_thresholds() {
    assert_eq!(rating("LCP", 2500.0), "good");
    assert_eq!(rating("LCP", 2501.0), "needs-improvement");
    assert_eq!(rating("LCP", 4001.0), "poor");
    assert_eq!(rating("INP", 200.0), "good");
    assert_eq!(rating("INP", 450.0), "needs-improvement");
    assert_eq!(rating("INP", 501.0), "poor");
    assert_eq!(rating("CLS", 0.1), "good");
    assert_eq!(rating("CLS", 0.2), "needs-improvement");
    assert_eq!(rating("CLS", 0.26), "poor");
}

#[test]
fn summaries_withhold_p75_below_the_sample_floor() {
    let thin = summary("LCP", MIN_SAMPLES - 1, Some(1800.0));
    assert_eq!(
        thin,
        json!({"metric":"LCP","samples":MIN_SAMPLES - 1,"p75":null,"rating":null,"sufficient":false})
    );
    let enough = summary("CLS", MIN_SAMPLES, Some(0.123_456));
    assert_eq!(
        enough,
        json!({"metric":"CLS","samples":MIN_SAMPLES,"p75":0.1235,"rating":"needs-improvement","sufficient":true})
    );
    let ms = summary("INP", MIN_SAMPLES, Some(180.4));
    assert_eq!(ms["p75"], 180.0);
    assert_eq!(summary("INP", 0, None)["p75"], Value::Null);
}

// ---------------------------------------------------------------------------------------------
// Database-backed tests

const DESKTOP: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

async fn setup() -> (PgPool, Router) {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    static MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    MIGRATED
        .get_or_init(|| async { sqlx::migrate!("../migrations").run(&pool).await.unwrap() })
        .await;
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));
    (pool, router)
}

async fn send(router: &Router, mut request: Request<Body>) -> (StatusCode, Value) {
    request.extensions_mut().insert(ConnectInfo(
        "203.0.113.54:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    send(router, builder.body(body).unwrap()).await
}

async fn register(router: &Router) -> String {
    let email = format!("{}@example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/auth/register",
        None,
        Some(json!({"email":email,"password":random_secret()})),
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn vital(pool: &PgPool, site: Uuid, path: &str, device: &str, metric: &str, value: f64) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,device_type,properties,traffic_class)
         VALUES($1,now()-interval '1 hour',$2,$2,'web_vital','https://vitals.test'||$3,$3,$4,$5,'human')",
    )
    .bind(site)
    .bind(Uuid::new_v4().to_string())
    .bind(path)
    .bind(device)
    .bind(json!({"metric":metric,"value":value}))
    .execute(pool)
    .await
    .unwrap();
}

async fn pageviews(pool: &PgPool, site: Uuid, path: &str, device: &str, count: i64) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,device_type,traffic_class)
         SELECT $1,now()-interval '1 hour',md5(random()::text),md5(random()::text),'pageview','https://vitals.test'||$2,$2,$3,'human'
         FROM generate_series(1,$4)",
    )
    .bind(site)
    .bind(path)
    .bind(device)
    .bind(count)
    .execute(pool)
    .await
    .unwrap();
}

fn metric<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|m| m["metric"] == name)
        .unwrap_or_else(|| panic!("{name} missing from {list}"))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn collected_vitals_are_stored_with_allowlisted_properties() {
    let (pool, router) = setup().await;
    let domain = format!("vitals-{}.example", Uuid::new_v4().simple());
    let (site, write_key): (Uuid, Uuid) = sqlx::query_as(
        "INSERT INTO sites(name,domain,allowed_origins) VALUES($1,$1,ARRAY[$2]) RETURNING id,write_key",
    )
    .bind(&domain)
    .bind(format!("https://{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let secret = random_secret();
    let sample = json!({"name":"web_vital","url":format!("https://{domain}/a"),"trackerVersion":"1.4.0",
               "eventId":Uuid::new_v4(),"properties":{"metric":"INP","value":184,"target":secret}});
    for body in [
        sample.clone(),
        sample, // Replay after a committed request whose response was lost.
        json!({"name":"web_vital","url":format!("https://{domain}/a"),"properties":{"metric":"FID","value":5}}),
    ] {
        let request = Request::post(format!("/api/collect/{write_key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, format!("https://{domain}"))
            .header(header::USER_AGENT, DESKTOP)
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(send(&router, request).await.0, StatusCode::ACCEPTED);
    }
    let mut stored: Vec<Value> = sqlx::query_scalar(
        "SELECT properties FROM events WHERE site_id=$1 AND event_name='web_vital'",
    )
    .bind(site)
    .fetch_all(&pool)
    .await
    .unwrap();
    stored.sort_by_key(|v| v.get("metric").is_some());
    assert_eq!(stored, vec![json!({}), json!({"metric":"INP","value":184})]);
    assert!(!json!(stored).to_string().contains(&secret));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn report_shows_p75_coverage_devices_pages_and_trend_to_members_only() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, created) = call(
        &router,
        "POST",
        "/api/sites",
        Some(&owner),
        Some(json!({"name":domain,"domain":domain,"timezone":"UTC"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let site: Uuid = created["id"].as_str().unwrap().parse().unwrap();
    let today = chrono::Utc::now().date_naive();
    let range = format!("from={}&to={today}", today - chrono::Duration::days(6));
    let uri = format!("/api/sites/{site}/web-vitals?{range}");

    // Empty sites report zero samples rather than failing.
    let (status, empty) = call(&router, "GET", &uri, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(metric(&empty["metrics"], "LCP")["samples"], 0);
    assert_eq!(metric(&empty["metrics"], "LCP")["p75"], Value::Null);
    assert_eq!(empty["coverage"], Value::Null);

    // /fast: MIN_SAMPLES desktop LCPs 1..=n*100 ms; /thin: a handful of mobile LCPs.
    for i in 1..=MIN_SAMPLES {
        vital(&pool, site, "/fast", "desktop", "LCP", (i * 100) as f64).await;
    }
    for _ in 0..3 {
        vital(&pool, site, "/thin", "mobile", "LCP", 9000.0).await;
    }
    vital(&pool, site, "/fast", "desktop", "CLS", 0.02).await;
    pageviews(&pool, site, "/fast", "desktop", MIN_SAMPLES * 2).await;
    pageviews(&pool, site, "/thin", "mobile", 30).await;

    let (status, report) = call(&router, "GET", &uri, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["minSamples"], MIN_SAMPLES);
    let lcp = metric(&report["metrics"], "LCP");
    assert_eq!(lcp["samples"], MIN_SAMPLES + 3);
    assert_eq!(lcp["sufficient"], true);
    assert!(lcp["p75"].as_f64().unwrap() > 0.0);
    // Insufficient CLS and INP samples: no p75 is shown.
    assert_eq!(metric(&report["metrics"], "CLS")["p75"], Value::Null);
    assert_eq!(metric(&report["metrics"], "INP")["samples"], 0);
    let pv = MIN_SAMPLES * 2 + 30;
    assert_eq!(report["pageViews"], pv);
    let coverage = report["coverage"].as_f64().unwrap();
    assert!(
        (coverage - (MIN_SAMPLES + 3) as f64 / pv as f64).abs() < 1e-3,
        "{coverage}"
    );

    let devices = report["devices"].as_array().unwrap();
    let desktop = devices.iter().find(|d| d["device"] == "desktop").unwrap();
    let desktop_lcp = metric(&desktop["metrics"], "LCP");
    // percentile_cont(0.75) over 100..=2000 step 100.
    assert_eq!(desktop_lcp["p75"], 1525.0);
    assert_eq!(desktop_lcp["rating"], "good");
    let mobile = devices.iter().find(|d| d["device"] == "mobile").unwrap();
    assert_eq!(metric(&mobile["metrics"], "LCP")["sufficient"], false);
    assert_eq!(metric(&mobile["metrics"], "LCP")["p75"], Value::Null);

    let pages = report["pages"].as_array().unwrap();
    assert_eq!(pages[0]["path"], "/fast");
    assert_eq!(pages[0]["pageViews"], MIN_SAMPLES * 2);
    assert_eq!(metric(&pages[0]["metrics"], "LCP")["p75"], 1525.0);

    let trend = report["trend"].as_array().unwrap();
    assert_eq!(trend.len(), 7);
    let samples: i64 = trend
        .iter()
        .map(|d| metric(&d["metrics"], "LCP")["samples"].as_i64().unwrap())
        .sum();
    assert_eq!(samples, MIN_SAMPLES + 3);

    // Device and page filters narrow every section, giving per-device and per-page trends.
    let get = |query: &str| format!("{uri}&{query}");
    let (_, mobile_only) = call(&router, "GET", &get("device=mobile"), Some(&owner), None).await;
    assert_eq!(metric(&mobile_only["metrics"], "LCP")["samples"], 3);
    assert_eq!(mobile_only["pageViews"], 30);
    let (_, page_only) = call(&router, "GET", &get("path=%2Ffast"), Some(&owner), None).await;
    assert_eq!(metric(&page_only["metrics"], "LCP")["samples"], MIN_SAMPLES);
    let (status, _) = call(&router, "GET", &get("device=x%27--"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Permissions: anonymous callers are rejected, strangers cannot see the site.
    let (status, _) = call(&router, "GET", &uri, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let stranger = register(&router).await;
    let (status, _) = call(&router, "GET", &uri, Some(&stranger), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Viewers can read it.
    let viewer = register(&router).await;
    let (_, me) = call(&router, "GET", "/api/auth/me", Some(&viewer), None).await;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2::uuid,'viewer')")
        .bind(site)
        .bind(me["id"].as_str().or(me["user"]["id"].as_str()).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = call(&router, "GET", &uri, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
}
