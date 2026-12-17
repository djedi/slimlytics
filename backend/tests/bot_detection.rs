//! Heuristic bot detection: ingest-time browser rules and the periodic rapid-browsing job.
//! Requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database.
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use slimlytics_backend::maintenance::{classify_rapid_visitors, refresh_daily_rollups};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

async fn pool() -> PgPool {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    pool
}

/// A site on a unique domain, returning (id, write key, server key, domain).
async fn site(pool: &PgPool) -> (Uuid, Uuid, Uuid, String) {
    let domain = format!("bots-{}.example", Uuid::new_v4().simple());
    let (id, write_key, server_key) = sqlx::query_as(
        "INSERT INTO sites(name,domain,allowed_origins) VALUES($1,$1,ARRAY[$2])
         RETURNING id,write_key,server_write_key",
    )
    .bind(&domain)
    .bind(format!("https://{domain}"))
    .fetch_one(pool)
    .await
    .unwrap();
    (id, write_key, server_key, domain)
}

fn collect(
    write_key: Uuid,
    domain: &str,
    user_agent: &str,
    ip: &str,
    body: Value,
) -> Request<Body> {
    let mut request = Request::post(format!("/api/collect/{write_key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, format!("https://{domain}"))
        .header(header::USER_AGENT, user_agent)
        .body(Body::from(body.to_string()))
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        format!("{ip}:443").parse::<std::net::SocketAddr>().unwrap(),
    ));
    request
}

async fn classes(pool: &PgPool, site: Uuid) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as(
        "SELECT path,traffic_class::text,bot_reason FROM events WHERE site_id=$1 ORDER BY occurred_at",
    )
    .bind(site)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn browser_collection_discards_webdriver_and_unrecognisable_clients_and_gates_goals() {
    let pool = pool().await;
    let (site, write_key, _, domain) = site(&pool).await;
    sqlx::query("INSERT INTO goals(site_id,name,event_name) VALUES($1,'Any page','pageview')")
        .bind(site)
        .execute(&pool)
        .await
        .unwrap();
    let router = app(AppState::new(
        pool.clone(),
        "01234567890123456789012345678901".into(),
        b"abcdefghijklmnopqrstuvwxyz012345".to_vec(),
    ));
    let url = |path: &str| format!("https://{domain}{path}");
    let cases = [
        // A tracker older than 1.2.0 sends no webdriver field and is still a person.
        (
            CHROME,
            "203.0.113.1",
            json!({"url":url("/old"),"trackerVersion":"1.1.0"}),
        ),
        (
            CHROME,
            "203.0.113.2",
            json!({"url":url("/human"),"webdriver":false,"trackerVersion":"1.2.0"}),
        ),
        (
            CHROME,
            "203.0.113.3",
            json!({"url":url("/driven"),"webdriver":true,"trackerVersion":"1.2.0"}),
        ),
        (
            "ScrapeClient/1.0",
            "203.0.113.4",
            json!({"url":url("/scripted")}),
        ),
        // Known crawlers keep their existing classification with no heuristic reason.
        (
            "Googlebot/2.1",
            "203.0.113.5",
            json!({"url":url("/crawler"),"webdriver":true}),
        ),
    ];
    for (user_agent, ip, body) in cases {
        let response = router
            .clone()
            .oneshot(collect(write_key, &domain, user_agent, ip, body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }
    let mut rows = classes(&pool, site).await;
    rows.sort();
    assert_eq!(
        rows,
        vec![
            ("/crawler".into(), "bot".into(), None),
            ("/driven".into(), "bot".into(), Some("webdriver".into())),
            ("/human".into(), "human".into(), None),
            ("/old".into(), "human".into(), None),
            (
                "/scripted".into(),
                "bot".into(),
                Some("unparseable-ua".into())
            ),
        ]
    );
    // Only human browser events complete goals, as with server ingestion.
    let mut completed: Vec<String> = sqlx::query_scalar(
        "SELECT e.path FROM goal_completions gc JOIN events e ON e.id=gc.event_id WHERE gc.site_id=$1",
    )
    .bind(site)
    .fetch_all(&pool)
    .await
    .unwrap();
    completed.sort();
    assert_eq!(completed, vec!["/human".to_string(), "/old".to_string()]);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn server_ingestion_keeps_app_http_clients_human() {
    let pool = pool().await;
    let (site, _, server_key, domain) = site(&pool).await;
    let router = app(AppState::new(
        pool.clone(),
        "01234567890123456789012345678901".into(),
        b"abcdefghijklmnopqrstuvwxyz012345".to_vec(),
    ));
    let mut request = Request::post("/api/ingest")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-slimlytics-server-key", server_key.to_string())
        .body(Body::from(
            json!({"events":[{
                "eventName":"pageview","url":format!("https://{domain}/app"),
                "clientIp":"203.0.113.30","userAgent":"BudgetApp/3.2 CFNetwork/1490.0.4 Darwin/23.2.0"
            }]})
            .to_string(),
        ))
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "198.51.100.10:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(
        classes(&pool, site).await,
        vec![("/app".into(), "human".into(), None)]
    );
}

/// Inserts browser events for one visitor: (seconds after `start`, event name, path, referrer host).
async fn visit(
    pool: &PgPool,
    site: Uuid,
    visitor: &str,
    start: DateTime<Utc>,
    events: &[(f64, &str, &str, Option<&str>)],
) {
    for (offset, name, path, referrer_host) in events {
        sqlx::query(
            "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer_host)
             VALUES($1,$2,$3,$3,$4,'https://example.com'||$5,$5,$6)",
        )
        .bind(site)
        .bind(start + Duration::milliseconds((offset * 1000.0) as i64))
        .bind(visitor)
        .bind(name)
        .bind(path)
        .bind(referrer_host)
        .execute(pool)
        .await
        .unwrap();
    }
}

fn pages(
    gap: f64,
    paths: &[&'static str],
) -> Vec<(f64, &'static str, &'static str, Option<&'static str>)> {
    paths
        .iter()
        .enumerate()
        .map(|(i, path)| (i as f64 * gap, "pageview", *path, None))
        .collect()
}

async fn class_by_visitor(pool: &PgPool, site: Uuid) -> Vec<(String, String, Option<String>, i64)> {
    sqlx::query_as(
        "SELECT visitor_id,traffic_class::text,bot_reason,count(*) FROM events WHERE site_id=$1
         GROUP BY 1,2,3 ORDER BY 1,2",
    )
    .bind(site)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn rapid_browsing_job_reclassifies_crawls_only_idempotently_and_reversibly() {
    let pool = pool().await;
    let (site, _, _, domain) = site(&pool).await;
    let yesterday = (Utc::now() - Duration::days(1))
        .date_naive()
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc();
    let six = ["/a", "/b", "/c", "/d", "/e", "/f"];
    // A crawl: six distinct pages a second apart, following its own links.
    let mut crawler = pages(1.0, &six);
    crawler[3].3 = Some(domain.as_str());
    visit(&pool, site, "crawler", yesterday, &crawler).await;
    // Fast single-page-app browsing that also clicks something.
    let mut spa = pages(1.0, &six);
    spa.push((7.0, "signup_click", "/f", None));
    visit(&pool, site, "spa", yesterday, &spa).await;
    // An app rewriting its own URL: many page views of one path.
    visit(&pool, site, "replay", yesterday, &pages(0.5, &["/"; 8])).await;
    // Arrived from a search engine.
    let mut searcher = pages(1.0, &six);
    searcher[0].3 = Some("www.google.com");
    visit(&pool, site, "searcher", yesterday, &searcher).await;
    // Reading at a human pace.
    visit(&pool, site, "reader", yesterday, &pages(30.0, &six)).await;
    // Too few pages to judge.
    visit(&pool, site, "brief", yesterday, &pages(0.5, &six[..4])).await;

    assert_eq!(classify_rapid_visitors(&pool, 2).await.unwrap(), 6);
    assert_eq!(
        classify_rapid_visitors(&pool, 2).await.unwrap(),
        0,
        "idempotent"
    );
    let rows = class_by_visitor(&pool, site).await;
    assert_eq!(
        rows,
        vec![
            ("brief".into(), "human".into(), None, 4),
            ("crawler".into(), "bot".into(), Some("rapid".into()), 6),
            ("reader".into(), "human".into(), None, 6),
            ("replay".into(), "human".into(), None, 8),
            ("searcher".into(), "human".into(), None, 6),
            ("spa".into(), "human".into(), None, 7),
        ]
    );

    // Rollups rebuilt after the job count only the human visitor-days.
    refresh_daily_rollups(&pool, 8).await.unwrap();
    let rollup: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT page_views,visitors,custom_events,bot_requests FROM daily_site_rollups
         WHERE site_id=$1 AND metric_date=$2",
    )
    .bind(site)
    .bind(yesterday.date_naive())
    .fetch_one(&pool)
    .await
    .unwrap();
    // spa, replay, searcher, reader and brief page views; the crawler only as bot requests.
    assert_eq!(rollup, (6 + 8 + 6 + 6 + 4, 5, 1, 6));

    // A later custom event shows a person: the visitor-day returns to human.
    visit(
        &pool,
        site,
        "crawler",
        yesterday,
        &[(20.0, "signup_click", "/f", None)],
    )
    .await;
    assert_eq!(classify_rapid_visitors(&pool, 2).await.unwrap(), 6);
    assert_eq!(classify_rapid_visitors(&pool, 2).await.unwrap(), 0);
    let crawler: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT DISTINCT traffic_class::text,bot_reason FROM events WHERE site_id=$1 AND visitor_id='crawler'",
    )
    .bind(site)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(crawler, vec![("human".into(), None)]);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn rapid_browsing_job_leaves_other_classifications_alone() {
    let pool = pool().await;
    let (site, _, _, _) = site(&pool).await;
    let today = Utc::now() - Duration::minutes(5);
    let six = ["/a", "/b", "/c", "/d", "/e", "/f"];
    visit(&pool, site, "named-crawler", today, &pages(1.0, &six)).await;
    sqlx::query("UPDATE events SET traffic_class='bot',automation_name='Googlebot',automation_category='crawler' WHERE site_id=$1")
        .bind(site)
        .execute(&pool)
        .await
        .unwrap();
    visit(&pool, site, "server", today, &pages(1.0, &six)).await;
    sqlx::query(
        "UPDATE events SET ingestion_source='server' WHERE site_id=$1 AND visitor_id='server'",
    )
    .bind(site)
    .execute(&pool)
    .await
    .unwrap();
    classify_rapid_visitors(&pool, 1).await.unwrap();
    assert_eq!(
        class_by_visitor(&pool, site).await,
        vec![
            ("named-crawler".into(), "bot".into(), None, 6),
            ("server".into(), "human".into(), None, 6),
        ]
    );
}

async fn send(router: &axum::Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
        .unwrap()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn dashboard_traffic_views_count_the_chosen_traffic() {
    let pool = pool().await;
    let router = app(AppState::new(
        pool.clone(),
        "01234567890123456789012345678901".into(),
        b"abcdefghijklmnopqrstuvwxyz012345".to_vec(),
    ));
    let email = format!("views+{}@example.com", Uuid::new_v4());
    let register = Request::post("/api/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"email":email,"password":"long-enough-password"}).to_string(),
        ))
        .unwrap();
    let (_, registered) = send(&router, register).await;
    let token = registered["token"].as_str().unwrap().to_owned();
    let domain = format!("views-{}.example", Uuid::new_v4().simple());
    let (status, created) = send(
        &router,
        authed(
            "POST",
            "/api/sites",
            &token,
            Some(json!({"name":"Views","domain":domain,"timezone":"UTC",
                        "allowed_origins":[format!("https://{domain}")],"retention_days":30})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let site = Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();

    // Yesterday, so the human trend comes from daily rollups and the others from raw events.
    let day = (Utc::now() - Duration::days(1)).date_naive();
    let noon = day.and_hms_opt(12, 0, 0).unwrap().and_utc();
    for (visitor, class, reason, pages) in [
        ("person-1", "human", None, 1),
        ("person-2", "human", None, 1),
        // A reason the rapid job never revisits, so other tests' job runs leave it alone.
        ("automated", "bot", Some("webdriver"), 3),
        ("googlebot", "bot", None, 1),
        ("office", "internal", None, 1),
    ] {
        for page in 0..pages {
            sqlx::query(
                "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
                   traffic_class,bot_reason)
                 VALUES($1,$2,$3,$3,'pageview','https://example.com/p','/p',$4::traffic_class,$5)",
            )
            .bind(site)
            .bind(noon + Duration::seconds(page))
            .bind(visitor)
            .bind(class)
            .bind(reason)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    refresh_daily_rollups(&pool, 8).await.unwrap();
    let range = format!("from={day}&to={day}");
    let get = |path: String| authed("GET", &path, &token, None);

    let (_, default) = send(&router, get(format!("/api/sites/{site}/overview?{range}"))).await;
    let (_, human) = send(
        &router,
        get(format!("/api/sites/{site}/overview?{range}&traffic=human")),
    )
    .await;
    assert_eq!(default, human, "the default view is the human view");
    for (view, views, visitors) in [("human", 2, 2), ("suspected", 5, 3), ("all", 6, 4)] {
        let (status, overview) = send(
            &router,
            get(format!("/api/sites/{site}/overview?{range}&traffic={view}")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overview}");
        assert_eq!(overview["views"]["current"], views, "{view}: {overview}");
        assert_eq!(overview["visitors"]["current"], visitors, "{view}");
        assert_eq!(
            overview["trend"][0]["pageViews"], views,
            "{view} trend: {overview}"
        );

        let (_, summaries) = send(
            &router,
            get(format!("/api/sites/summary?{range}&traffic={view}")),
        )
        .await;
        let summary = summaries
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["siteId"] == site.to_string())
            .unwrap();
        assert_eq!(summary["views"], views, "{view} summary: {summary}");
        assert_eq!(summary["visitors"]["current"], visitors, "{view} summary");
        assert_eq!(
            summary["trend"][0]["pageViews"], views,
            "{view} summary trend"
        );

        let (_, pages) = send(
            &router,
            get(format!(
                "/api/sites/{site}/reports/pages?{range}&traffic={view}"
            )),
        )
        .await;
        assert_eq!(pages[0]["views"], views, "{view} pages: {pages}");
    }

    let (status, _) = send(
        &router,
        get(format!("/api/sites/{site}/overview?{range}&traffic=bots")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &router,
        get(format!(
            "/api/sites/{site}/reports/pages?{range}&traffic=everything"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, excluded) = send(
        &router,
        get(format!("/api/sites/{site}/excluded-traffic?{range}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        excluded,
        json!({"total":3,"byReason":[{"reason":"webdriver","events":3}]})
    );
}
