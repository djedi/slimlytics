//! Privacy-safe automatic tracker events at the collector (issue #153).
//! Requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database.
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

async fn pool() -> PgPool {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    static MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    MIGRATED
        .get_or_init(|| async { sqlx::migrate!("../migrations").run(&pool).await.unwrap() })
        .await;
    pool
}

/// Secrets are generated per run; nothing is hardcoded.
fn random_secret() -> String {
    Uuid::new_v4().simple().to_string()
}

fn collect(write_key: Uuid, domain: &str, body: Value) -> Request<Body> {
    let mut request = Request::post(format!("/api/collect/{write_key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, format!("https://{domain}"))
        .header(header::USER_AGENT, CHROME)
        .body(Body::from(body.to_string()))
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "203.0.113.40:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    request
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn automatic_events_are_stored_with_allowlisted_properties_only() {
    let pool = pool().await;
    let domain = format!("auto-{}.example", Uuid::new_v4().simple());
    let (site, write_key): (Uuid, Uuid) = sqlx::query_as(
        "INSERT INTO sites(name,domain,allowed_origins) VALUES($1,$1,ARRAY[$2]) RETURNING id,write_key",
    )
    .bind(&domain)
    .bind(format!("https://{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));
    let secret = random_secret();
    let page = format!("https://{domain}/pricing");
    let cases = [
        json!({"name":"form_submit","url":page,"trackerVersion":"1.3.0",
               "properties":{"form":"contact","method":"post","email":secret,"fieldValue":secret}}),
        json!({"name":"outbound","url":page,
               "properties":{"url":format!("https://other.example/x?token={secret}"),"label":secret}}),
        json!({"name":"404","url":format!("https://{domain}/gone"),"properties":{"path":"/gone"}}),
        json!({"name":"signup","url":page,"properties":{"plan":"pro"}}),
    ];
    for body in cases {
        let response = router
            .clone()
            .oneshot(collect(write_key, &domain, body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }
    let mut rows: Vec<(String, Value)> = sqlx::query_as(
        "SELECT event_name,properties FROM events WHERE site_id=$1 AND event_name<>'pageview'",
    )
    .bind(site)
    .fetch_all(&pool)
    .await
    .unwrap();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        rows,
        vec![
            ("404".into(), json!({"path":"/gone"})),
            (
                "form_submit".into(),
                json!({"form":"contact","method":"post"})
            ),
            ("outbound".into(), json!({"url":"https://other.example/x"})),
            ("signup".into(), json!({"plan":"pro"})),
        ]
    );
    let stored: Vec<Value> = rows.into_iter().map(|row| row.1).collect();
    assert!(!json!(stored).to_string().contains(&secret));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn oversized_automatic_payloads_are_rejected() {
    let pool = pool().await;
    let domain = format!("auto-big-{}.example", Uuid::new_v4().simple());
    let (write_key,): (Uuid,) = sqlx::query_as(
        "INSERT INTO sites(name,domain,allowed_origins) VALUES($1,$1,ARRAY[$2]) RETURNING write_key",
    )
    .bind(&domain)
    .bind(format!("https://{domain}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));
    let body = json!({"name":"js_error","url":format!("https://{domain}/"),
                      "properties":{"message":"x".repeat(20 * 1024)}});
    let response = router
        .oneshot(collect(write_key, &domain, body))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
