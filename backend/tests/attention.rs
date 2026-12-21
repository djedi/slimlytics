use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

/// The attention feed ranks real problems across the caller's sites only, explains each with
/// evidence, a recommendation and a deep link, ignores low-volume noise, and reports sites it
/// could not fully judge as partial.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn attention_ranks_findings_across_member_sites() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));
    let alice = register(&router).await;
    let bob = register(&router).await;
    let shop = create_site(&router, &alice).await;
    let quiet = create_site(&router, &alice).await;
    let down = create_site(&router, &alice).await;
    let fresh = create_site(&router, &alice).await;
    let foreign = create_site(&router, &bob).await;
    for site in [&shop, &quiet, &down, &foreign] {
        age(&pool, site).await;
    }

    let now = Utc::now();
    let before = now - Duration::days(10);
    let recent = now - Duration::days(2);
    // Shop: 200 mobile visitors before (40 from Google to /guide, 40 from ChatGPT, 40 of them
    // converting), 60 now (5 Google, 5 ChatGPT, 15 from a brand-new referrer, none converting).
    let goal = create_goal(&pool, &shop).await;
    // Continuing a session across the lower boundary must not dilute the prior rate.
    let start = (now - Duration::days(14))
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc();
    let crossing = pageview(
        &pool,
        &shop,
        start - Duration::minutes(3),
        "/",
        None,
        "mobile",
    )
    .await;
    convert(&pool, &shop, &goal, &crossing, start - Duration::minutes(3)).await;
    sqlx::query("INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,device_type) VALUES($1::uuid,$2,$3,$3,'pageview','https://example.test/','/','mobile')")
        .bind(&shop).bind(start).bind(&crossing).execute(&pool).await.unwrap();
    for n in 0..200 {
        let referrer = match n {
            0..40 => Some("www.google.com"),
            40..80 => Some("chatgpt.com"),
            _ => None,
        };
        let path = if n < 40 { "/guide" } else { "/" };
        let visitor = pageview(&pool, &shop, before, path, referrer, "mobile").await;
        if (80..120).contains(&n) {
            convert(&pool, &shop, &goal, &visitor, before).await;
        }
    }
    for n in 0..60 {
        let referrer = match n {
            0..5 => Some("www.google.com"),
            5..10 => Some("chatgpt.com"),
            10..25 => Some("news.example"),
            _ => None,
        };
        let path = if n < 5 { "/guide" } else { "/" };
        pageview(&pool, &shop, recent, path, referrer, "mobile").await;
    }
    // Quiet: a small, steady site and a tiny spike that must not register.
    for at in [before, before, recent, recent, recent, recent, recent] {
        pageview(&pool, &quiet, at, "/", Some("tiny.example"), "desktop").await;
    }
    // Down: steady traffic that stopped two days ago.
    for hour in 0..300 {
        let at = now - Duration::days(2) - Duration::minutes(hour * 60);
        pageview(&pool, &down, at, "/", None, "desktop").await;
    }
    sqlx::query(
        "INSERT INTO collection_health(site_id,accepted_total,last_accepted_at)
         VALUES($1::uuid,300,$2)
         ON CONFLICT (site_id) DO UPDATE SET last_accepted_at=$2",
    )
    .bind(&down)
    .bind(now - Duration::days(2))
    .execute(&pool)
    .await
    .unwrap();
    // Bob's site collapses; Alice must never see it.
    for _ in 0..300 {
        pageview(&pool, &foreign, before, "/", None, "desktop").await;
    }

    let (status, body) = call(&router, "/api/portfolio/attention?days=7", Some(&alice)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let findings = body["findings"].as_array().unwrap();
    assert!(
        findings.iter().all(|f| f["siteId"] != foreign.as_str()),
        "{body}"
    );
    assert!(
        findings.iter().all(|f| f["siteId"] != quiet.as_str()),
        "low volume is noise: {body}"
    );
    let kinds = |site: &str| -> Vec<String> {
        findings
            .iter()
            .filter(|f| f["siteId"] == site)
            .map(|f| f["kind"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut shop_kinds = kinds(&shop);
    shop_kinds.sort();
    assert_eq!(
        shop_kinds,
        [
            "aiReferralChange",
            "deviceConversionDrop",
            "newReferral",
            "organicDecline",
            "unusualTraffic"
        ],
        "{body}"
    );
    assert_eq!(kinds(&down), ["trackingOutage"], "{body}");
    // Priority order: the outage and high-severity drops come before the low-severity referral.
    let position = |kind: &str| findings.iter().position(|f| f["kind"] == kind).unwrap();
    assert!(position("newReferral") > position("trackingOutage"));
    let organic = &findings[position("organicDecline")];
    assert_eq!(organic["evidence"]["path"], "/guide");
    assert_eq!(organic["evidence"]["previous"], 40.0);
    assert_eq!(organic["link"]["view"], "pages");
    assert_eq!(
        organic["link"]["from"],
        json!((now - Duration::days(7)).date_naive())
    );
    assert_eq!(
        organic["link"]["to"],
        json!((now - Duration::days(1)).date_naive())
    );
    assert_eq!(
        organic["link"]["filter"],
        json!({"dimension": "page", "value": "/guide"})
    );
    assert!(organic["recommendation"].as_str().unwrap().len() > 10);
    let referral = &findings[position("newReferral")];
    assert_eq!(referral["evidence"]["host"], "news.example");
    let device = &findings[position("deviceConversionDrop")];
    assert_eq!(device["evidence"]["previousSessions"], 200.0);
    assert_eq!(device["evidence"]["previousRate"], 20.0);
    assert_eq!(device["evidence"]["rate"], 0.0);

    let partial = body["partial"].as_array().unwrap();
    assert_eq!(
        partial,
        &vec![
            json!({"siteId": fresh, "siteName": site_name(&pool, &fresh).await, "reason": "shortHistory"})
        ],
        "{body}"
    );
    assert_eq!(body["sitesChecked"], 4);

    // Filter before ranking, not after the report limit.
    let uri = format!(
        "/api/sites/{shop}/reports/pages?from={}&to={}&limit=1&focus=page%3A%2Fguide",
        recent.date_naive(),
        now.date_naive()
    );
    let (status, rows) = call(&router, &uri, Some(&alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["value"], "/guide");
    assert_eq!(rows[0]["visitors"], 5);

    // Opportunity sort puts the most visitors at stake first.
    let (status, body) = call(
        &router,
        "/api/portfolio/attention?days=7&sort=opportunity",
        Some(&alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let values: Vec<f64> = body["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["opportunity"].as_f64().unwrap())
        .collect();
    assert!(values.windows(2).all(|w| w[0] >= w[1]), "{values:?}");

    // Failures: bad parameters and missing credentials.
    for uri in [
        "/api/portfolio/attention?days=3",
        "/api/portfolio/attention?sort=random",
        "/api/portfolio/attention?unknown=1",
    ] {
        let (status, _) = call(&router, uri, Some(&alice)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
    }
    let (status, _) = call(&router, "/api/portfolio/attention", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A user with no sites sees a quiet, complete response.
    let carol = register(&router).await;
    let (status, body) = call(&router, "/api/portfolio/attention", Some(&carol)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["findings"], json!([]));
    assert_eq!(body["partial"], json!([]));
}

async fn age(pool: &PgPool, site: &str) {
    sqlx::query(
        "UPDATE sites SET created_at=now()-interval '60 days',
           tracking_history_start=now()-interval '60 days' WHERE id=$1::uuid",
    )
    .bind(site)
    .execute(pool)
    .await
    .unwrap();
}

async fn site_name(pool: &PgPool, site: &str) -> String {
    sqlx::query_scalar("SELECT name FROM sites WHERE id=$1::uuid")
        .bind(site)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn pageview(
    pool: &PgPool,
    site: &str,
    at: DateTime<Utc>,
    path: &str,
    referrer: Option<&str>,
    device: &str,
) -> String {
    let visitor = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           referrer,referrer_host,device_type)
         VALUES($1::uuid,$2,$3,$3,'pageview','https://example.test'||$4,$4,
           CASE WHEN $5::text IS NULL THEN NULL ELSE 'https://'||$5||'/' END,$5,$6)",
    )
    .bind(site)
    .bind(at)
    .bind(&visitor)
    .bind(path)
    .bind(referrer)
    .bind(device)
    .execute(pool)
    .await
    .unwrap();
    visitor
}

async fn create_goal(pool: &PgPool, site: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO goals(site_id,name,event_name) VALUES($1::uuid,'Signup','signup') RETURNING id",
    )
    .bind(site)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn convert(pool: &PgPool, site: &str, goal: &Uuid, visitor: &str, at: DateTime<Utc>) {
    let at = at + Duration::minutes(1);
    let event: Uuid = sqlx::query_scalar(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,device_type)
         VALUES($1::uuid,$2,$3,$3,'signup','https://example.test/','/','mobile') RETURNING id",
    )
    .bind(site)
    .bind(at)
    .bind(visitor)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at)
         VALUES($1,$2,$3::uuid,$4,$5)",
    )
    .bind(goal)
    .bind(event)
    .bind(site)
    .bind(visitor)
    .bind(at)
    .execute(pool)
    .await
    .unwrap();
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn register(router: &Router) -> String {
    let email = format!("{}@example.test", Uuid::new_v4().simple());
    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"email": email, "password": random_secret()}).to_string(),
        ))
        .unwrap();
    let (status, body) = send(router, request).await;
    assert!(status.is_success(), "{status}: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn create_site(router: &Router, token: &str) -> String {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let request = Request::builder()
        .method("POST")
        .uri("/api/sites")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(
            json!({"name": domain, "domain": domain, "timezone": "UTC",
                   "allowed_origins": [format!("https://{domain}")]})
            .to_string(),
        ))
        .unwrap();
    let (status, body) = send(router, request).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn call(router: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    send(router, builder.body(Body::empty()).unwrap()).await
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
