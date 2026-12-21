use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{Duration, NaiveTime, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

/// The portfolio comparison reads revenue per currency (never summed across currencies),
/// for both the period and its comparison window, from the same traffic view as the rest of
/// the summary, and only for sites the caller is a member of.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn site_summaries_report_revenue_per_currency_and_period() {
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
    let blog = create_site(&router, &alice).await;
    let other = create_site(&router, &bob).await;

    let to = Utc::now().date_naive() - Duration::days(1);
    let from = to - Duration::days(6);
    let current = from
        .and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap())
        .and_utc();
    let previous = current - Duration::days(7);
    for (site, at, amount, currency, class) in [
        (&shop, current, Some("10.50"), Some("USD"), "human"),
        (&shop, current, Some("4.50"), Some("USD"), "human"),
        (&shop, current, Some("7"), Some("EUR"), "human"),
        (&shop, current, Some("2"), None, "human"),
        // Bots are excluded by default; internal traffic is excluded even in all traffic.
        (&shop, current, Some("1000"), Some("USD"), "bot"),
        (&shop, current, Some("500"), Some("USD"), "internal"),
        (&shop, previous, Some("3"), Some("USD"), "human"),
        (&shop, previous, Some("9"), Some("GBP"), "human"),
        (&shop, current, None, None, "human"),
        (&other, current, Some("100"), Some("USD"), "human"),
    ] {
        insert(&pool, site, at, amount, currency, class).await;
    }

    let range = format!("from={from}&to={to}");
    let (status, body) = call(&router, &format!("/api/sites/summary?{range}"), &alice).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 2, "only Alice's sites: {body}");
    assert!(rows.iter().all(|row| row["siteId"] != other.as_str()));
    let find = |id: &str| rows.iter().find(|row| row["siteId"] == id).unwrap().clone();

    assert_eq!(
        find(&shop)["revenue"],
        json!([
            {"currency": "EUR", "current": 7.0, "previous": 0.0},
            {"currency": "GBP", "current": 0.0, "previous": 9.0},
            {"currency": "USD", "current": 15.0, "previous": 3.0},
            {"currency": null, "current": 2.0, "previous": 0.0}
        ])
    );
    // A site without revenue events reports an empty list, not zeros in some currency.
    assert_eq!(find(&blog)["revenue"], json!([]));

    // The "all traffic" view includes the bot purchase.
    let (_, body) = call(
        &router,
        &format!("/api/sites/summary?{range}&traffic=all"),
        &alice,
    )
    .await;
    let row = body
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["siteId"] == shop.as_str())
        .unwrap()
        .clone();
    let usd = row["revenue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["currency"] == "USD")
        .unwrap()
        .clone();
    assert_eq!(usd["current"], json!(1015.0));

    // Unauthenticated callers see nothing.
    let (status, _) = call_with(&router, &format!("/api/sites/summary?{range}"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

async fn insert(
    pool: &PgPool,
    site: &str,
    at: chrono::DateTime<Utc>,
    amount: Option<&str>,
    currency: Option<&str>,
    class: &str,
) {
    let visitor = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           traffic_class,revenue_amount,revenue_currency)
         VALUES($1::uuid,$2,$3,$3,'purchase','https://example.test/buy','/buy',
           $4::traffic_class,$5::numeric,$6)",
    )
    .bind(site)
    .bind(at)
    .bind(visitor)
    .bind(class)
    .bind(amount)
    .bind(currency)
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

async fn call(router: &Router, uri: &str, token: &str) -> (StatusCode, Value) {
    call_with(router, uri, Some(token)).await
}

async fn call_with(router: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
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
