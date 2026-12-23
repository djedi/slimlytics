//! RevenueCat adapter for revenue attribution. Every authorization value, password and fixture
//! ID is generated at runtime; fixtures are synthetic sandbox webhooks, never live data.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use serde_json::{json, Value};
use slimlytics_backend::{app, identity::derive_ids, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/133.0";
const IP: &str = "198.51.100.47";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn revenuecat_webhooks_flow_through_the_conversion_pipeline() {
    let (pool, router, identity) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let path = format!("/api/sites/{site}/integrations/revenuecat");

    // Off by default.
    let (status, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);

    // Permissions: strangers get 404, viewers can read status but not connect or disconnect.
    let stranger = register(&router).await;
    let secret = auth_value();
    let connect = json!({"authorizationHeader": secret, "liveMode": false});
    let (status, _) = call(
        &router,
        "PUT",
        &path,
        Some(&stranger),
        Some(connect.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let viewer = register(&router).await;
    add_viewer(&router, &pool, &site, &viewer).await;
    let (status, _) = call(&router, "PUT", &path, Some(&viewer), Some(connect.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // RevenueCat API keys and weak values are refused.
    for field in ["signingSecret", "secretKey"] {
        let (status, _) = call(
            &router,
            "PUT",
            &path,
            Some(&owner),
            Some(json!({(field): auth_value()})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    for bad in [
        format!("sk_{}", auth_value()),
        format!("appl_{}", auth_value()),
        "short".to_owned(),
    ] {
        let body = json!({ "authorizationHeader": bad });
        let (status, _) = call(&router, "PUT", &path, Some(&owner), Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // Step 1 issues the webhook URL; webhooks are refused until the value is pasted.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], false);
    let hook = res["webhookPath"].as_str().unwrap().to_owned();
    assert!(hook.starts_with("/api/integrations/revenuecat/"));
    assert!(res["events"]
        .as_array()
        .unwrap()
        .contains(&json!("CANCELLATION")));
    let (_, res) = call(&router, "GET", &path, Some(&viewer), None).await;
    assert_eq!(res["canEdit"], false);
    assert!(res["webhookPath"].is_null(), "viewers never see the URL");
    let probe = webhook("RENEWAL", "SANDBOX", json!({}));
    assert_eq!(
        deliver(&router, &hook, &probe, Some(&secret)).await.0,
        StatusCode::BAD_REQUEST
    );

    // Step 2 stores the value (encrypted) and keeps the URL.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(connect)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], true);
    assert_eq!(res["webhookPath"], hook.as_str());
    assert!(!res.to_string().contains(&secret));
    let stored: String = sqlx::query_scalar(
        "SELECT secret_sealed FROM revenuecat_connections WHERE site_id=$1::uuid",
    )
    .bind(&site)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!stored.contains(&secret));

    call(
        &router,
        "PUT",
        &format!("/api/sites/{site}/revenue-attribution"),
        Some(&owner),
        Some(json!({"enabled": true})),
    )
    .await;
    let buyer = derive_ids(&identity, &site, IP, UA, Utc::now()).visitor_id;
    pageview(&pool, &site, &buyer, Some("www.google.com")).await;

    let tx = fixture_id();
    let now_ms = Utc::now().timestamp_millis();
    let sale = webhook(
        "INITIAL_PURCHASE",
        "SANDBOX",
        json!({"transaction_id": tx, "original_transaction_id": tx, "currency": "USD",
               "price_in_purchased_currency": 120.0, "price": 120.0, "purchased_at_ms": now_ms,
               "event_timestamp_ms": now_ms, "app_user_id": "rc-user-7", "period_type": "NORMAL",
               "subscriber_attributes": {
                   "slimlytics_client_ip": {"value": IP, "updated_at_ms": now_ms},
                   "slimlytics_user_agent": {"value": UA, "updated_at_ms": now_ms}}}),
    );

    // Authenticity: missing and wrong values and unknown endpoints are rejected.
    assert_eq!(
        deliver(&router, &hook, &sale, None).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&auth_value())).await.0,
        StatusCode::BAD_REQUEST
    );
    let unknown = format!("/api/integrations/revenuecat/{}/webhook", Uuid::new_v4());
    assert_eq!(
        deliver(&router, &unknown, &sale, Some(&secret)).await.0,
        StatusCode::NOT_FOUND
    );

    // A production event on a sandbox connection is ignored, never recorded.
    let live = webhook(
        "RENEWAL",
        "PRODUCTION",
        json!({"transaction_id": fixture_id(), "currency": "USD",
               "price_in_purchased_currency": 5.0, "purchased_at_ms": now_ms}),
    );
    let (_, res) = deliver(&router, &hook, &live, Some(&secret)).await;
    assert_eq!(res["status"], "ignored", "{res}");

    // Out of order: the refund arrives before its purchase and is held.
    let refund = webhook(
        "CANCELLATION",
        "SANDBOX",
        json!({"transaction_id": tx, "currency": "USD", "cancel_reason": "CUSTOMER_SUPPORT",
               "price_in_purchased_currency": -120.0, "price": -120.0,
               "purchased_at_ms": now_ms, "event_timestamp_ms": now_ms}),
    );
    let (status, res) = deliver(&router, &hook, &refund, Some(&secret)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "deferred");
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["pendingRefunds"], 1);

    // The sale is attributed to search and the held refund applied; retries are duplicates.
    let bearer = format!("Bearer {secret}");
    let (status, res) = deliver(&router, &hook, &sale, Some(&bearer)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "recorded");
    assert_eq!(res["channel"], "search");
    let (_, res) = deliver(&router, &hook, &sale, Some(&secret)).await;
    assert_eq!(res["status"], "duplicate");
    let (_, res) = deliver(&router, &hook, &refund, Some(&secret)).await;
    assert_eq!(res["status"], "duplicate", "{res}");

    // A plain unsubscribe is not a refund; a JPY renewal without hints lands in unknown.
    let unsubscribe = webhook(
        "CANCELLATION",
        "SANDBOX",
        json!({"transaction_id": fixture_id(), "currency": "USD", "cancel_reason": "UNSUBSCRIBE",
               "price_in_purchased_currency": 9.99, "event_timestamp_ms": now_ms}),
    );
    let (_, res) = deliver(&router, &hook, &unsubscribe, Some(&secret)).await;
    assert_eq!(res["status"], "ignored", "{res}");
    let renewal = webhook(
        "RENEWAL",
        "SANDBOX",
        json!({"transaction_id": fixture_id(), "currency": "JPY",
               "price_in_purchased_currency": 500, "purchased_at_ms": now_ms}),
    );
    let (_, res) = deliver(&router, &hook, &renewal, Some(&secret)).await;
    assert_eq!(res["channel"], "unknown", "{res}");

    let today = Utc::now().date_naive();
    let (_, report) = call(
        &router,
        "GET",
        &format!("/api/sites/{site}/revenue-attribution?from={today}&to={today}"),
        Some(&owner),
        None,
    )
    .await;
    assert!(
        report["byCurrency"].as_array().unwrap().is_empty(),
        "sandbox must not inflate revenue: {report}"
    );
    let totals: Vec<(String, String, String, f64, bool)> = sqlx::query_as(
        "SELECT trim(currency),channel,kind,sum(amount)::float8,bool_and(sandbox)
         FROM revenue_conversions WHERE site_id=$1::uuid GROUP BY currency,channel,kind
         ORDER BY currency,kind",
    )
    .bind(&site)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        totals,
        vec![
            (
                "JPY".into(),
                "unknown".into(),
                "conversion".into(),
                500.0,
                true
            ),
            (
                "USD".into(),
                "search".into(),
                "conversion".into(),
                120.0,
                true
            ),
            ("USD".into(), "search".into(), "refund".into(), 120.0, true)
        ]
    );
    let customer: Option<String> = sqlx::query_scalar(
        "SELECT customer_hash FROM revenue_conversions WHERE site_id=$1::uuid AND idempotency_key=$2",
    )
    .bind(&site)
    .bind(format!("test:revenuecat:transaction:{tx}"))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(customer.is_some_and(|c| !c.contains("rc-user-7")));

    // Tenant isolation: another site's endpoint rejects this site's value.
    let other_owner = register(&router).await;
    let other_site = create_site(&router, &other_owner).await;
    let (_, other) = call(
        &router,
        "PUT",
        &format!("/api/sites/{other_site}/integrations/revenuecat"),
        Some(&other_owner),
        Some(json!({"authorizationHeader": auth_value()})),
    )
    .await;
    let other_hook = other["webhookPath"].as_str().unwrap().to_owned();
    assert_ne!(other_hook, hook);
    assert_eq!(
        deliver(&router, &other_hook, &renewal, Some(&secret))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Mode cannot be flipped silently.
    let (status, _) = call(
        &router,
        "PUT",
        &path,
        Some(&owner),
        Some(json!({"liveMode": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Status reflects activity; disconnect retires the URL and held refunds, keeps history.
    let orphan = webhook(
        "CANCELLATION",
        "SANDBOX",
        json!({"transaction_id": fixture_id(), "currency": "EUR",
               "cancel_reason": "CUSTOMER_SUPPORT", "price_in_purchased_currency": -3.0,
               "event_timestamp_ms": now_ms}),
    );
    deliver(&router, &hook, &orphan, Some(&secret)).await;
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["lastEventType"], "CANCELLATION");
    assert_eq!(res["lastStatus"], "deferred");
    assert_eq!(res["pendingRefunds"], 1);
    let (status, _) = call(&router, "DELETE", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(&router, "DELETE", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&secret)).await.0,
        StatusCode::NOT_FOUND
    );
    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM revenue_pending_refunds WHERE site_id=$1::uuid AND provider='revenuecat'",
    )
    .bind(&site)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(held, 0);
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM revenue_conversions WHERE site_id=$1::uuid")
            .bind(&site)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, 3, "sale, refund and renewal are retained");
}

/// A random authorization header value with no fixed prefix.
fn auth_value() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// A random numeric store transaction ID.
fn fixture_id() -> String {
    (Uuid::new_v4().as_u128() % 1_000_000_000_000_000).to_string()
}

fn webhook(kind: &str, environment: &str, fields: Value) -> String {
    let mut event = json!({"type": kind, "id": Uuid::new_v4().to_string().to_uppercase(),
                           "environment": environment, "store": "APP_STORE",
                           "product_id": "pro_monthly"});
    if let (Some(e), Value::Object(f)) = (event.as_object_mut(), fields) {
        e.extend(f);
    }
    json!({"api_version": "1.0", "event": event}).to_string()
}

async fn deliver(
    router: &Router,
    path: &str,
    body: &str,
    auth: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(auth) = auth {
        builder = builder.header("authorization", auth);
    }
    send(router, builder.body(Body::from(body.to_owned())).unwrap()).await
}

async fn add_viewer(router: &Router, pool: &PgPool, site: &str, token: &str) {
    let (_, me) = call(router, "GET", "/api/auth/me", Some(token), None).await;
    sqlx::query(
        "INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2::uuid,'viewer')",
    )
    .bind(site)
    .bind(me["id"].as_str().or(me["user"]["id"].as_str()).unwrap())
    .execute(pool)
    .await
    .unwrap();
}

async fn pageview(pool: &PgPool, site: &str, visitor: &str, host: Option<&str>) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           referrer_host,traffic_class)
         VALUES($1::uuid,now()-interval '1 minute',$2,$2,'pageview','https://example.test/','/',$3,'human')",
    )
    .bind(site)
    .bind(visitor)
    .bind(host)
    .execute(pool)
    .await
    .unwrap();
}

async fn setup() -> (PgPool, Router, Vec<u8>) {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    static MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    MIGRATED
        .get_or_init(|| async { sqlx::migrate!("../migrations").run(&pool).await.unwrap() })
        .await;
    let secret = random_secret().into_bytes();
    let router = app(AppState::new(pool.clone(), random_secret(), secret.clone()));
    (pool, router, secret)
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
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

async fn create_site(router: &Router, token: &str) -> String {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        Some(token),
        Some(json!({"name":domain,"domain":domain,"timezone":"UTC","allowed_origins":[format!("https://{domain}")]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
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
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => builder.body(Body::from(body.to_string())).unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    send(router, request).await
}

async fn send(router: &Router, mut request: Request<Body>) -> (StatusCode, Value) {
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            9,
        ))));
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
