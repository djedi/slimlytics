//! Lemon Squeezy adapter for revenue attribution. Every signing secret, password and fixture ID
//! is generated at runtime; fixtures are synthetic test-mode webhooks, never live data.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use slimlytics_backend::{app, identity::derive_ids, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/133.0";
const IP: &str = "198.51.100.31";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn lemon_squeezy_webhooks_flow_through_the_conversion_pipeline() {
    let (pool, router, identity) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let path = format!("/api/sites/{site}/integrations/lemonsqueezy");

    // Off by default.
    let (status, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);

    // Permissions: strangers get 404, viewers can read status but not connect or disconnect.
    let stranger = register(&router).await;
    let secret = signing_secret();
    let connect = json!({"signingSecret": secret, "liveMode": false});
    let (status, _) = call(
        &router,
        "PUT",
        &path,
        Some(&stranger),
        Some(connect.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&router, "GET", &path, Some(&stranger), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let viewer = register(&router).await;
    add_viewer(&router, &pool, &site, &viewer).await;
    let (status, _) = call(&router, "PUT", &path, Some(&viewer), Some(connect.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(&router, "GET", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(res["canEdit"], false);

    // API keys (JWTs) and weak secrets are refused.
    for bad in [format!("eyJ{}", signing_secret()), "short".to_owned()] {
        let body = json!({ "signingSecret": bad });
        let (status, _) = call(&router, "PUT", &path, Some(&owner), Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // Step 1 issues the webhook URL; webhooks are refused until the secret is pasted.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], false);
    let hook = res["webhookPath"].as_str().unwrap().to_owned();
    assert!(hook.starts_with("/api/integrations/lemonsqueezy/"));
    assert!(res["events"]
        .as_array()
        .unwrap()
        .contains(&json!("order_refunded")));
    let probe = webhook("order_created", true, json!({}), json!({}));
    assert_eq!(
        deliver(&router, &hook, &probe, Some(&sign(&probe, &secret)))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Step 2 stores the secret (encrypted) and keeps the URL.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(connect)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], true);
    assert_eq!(res["webhookPath"], hook.as_str());
    assert!(!res.to_string().contains(&secret));
    let stored: String = sqlx::query_scalar(
        "SELECT secret_sealed FROM lemonsqueezy_connections WHERE site_id=$1::uuid",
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

    let order = fixture_id();
    let sale = webhook(
        "order_created",
        true,
        json!({"slimlytics_client_ip": IP, "slimlytics_user_agent": UA}),
        json!({"type": "orders", "id": order, "attributes": {
            "status": "paid", "currency": "USD", "total": 12000, "customer_id": 4242,
            "created_at": Utc::now().to_rfc3339(), "refunded": false, "refunded_amount": 0}}),
    );

    // Authenticity: missing, forged, tampered and unknown endpoints are rejected.
    assert_eq!(
        deliver(&router, &hook, &sale, None).await.0,
        StatusCode::BAD_REQUEST
    );
    let forged = sign(&sale, &signing_secret());
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&forged)).await.0,
        StatusCode::BAD_REQUEST
    );
    let good = sign(&sale, &secret);
    let tampered = sale.replace("12000", "99999");
    assert_eq!(
        deliver(&router, &hook, &tampered, Some(&good)).await.0,
        StatusCode::BAD_REQUEST
    );
    let unknown = format!("/api/integrations/lemonsqueezy/{}/webhook", Uuid::new_v4());
    assert_eq!(
        deliver(&router, &unknown, &sale, Some(&good)).await.0,
        StatusCode::NOT_FOUND
    );

    // A live-mode event on a test-mode connection is ignored, never recorded.
    let live = webhook(
        "order_created",
        false,
        json!({}),
        json!({"type": "orders", "id": fixture_id(),
               "attributes": {"status": "paid", "currency": "USD", "total": 500}}),
    );
    let (_, res) = deliver(&router, &hook, &live, Some(&sign(&live, &secret))).await;
    assert_eq!(res["status"], "ignored", "{res}");

    // Out of order: a partial refund (cumulative 20.00) arrives before its order and is held.
    let refund = |cumulative: i64| {
        webhook(
            "order_refunded",
            true,
            json!({}),
            json!({"type": "orders", "id": order, "attributes": {
                "status": if cumulative == 12000 { "refunded" } else { "partial_refund" },
                "currency": "USD", "total": 12000, "refunded": true, "refunded_amount": cumulative,
                "refunded_at": Utc::now().to_rfc3339(), "created_at": Utc::now().to_rfc3339()}}),
        )
    };
    let first = refund(2000);
    let (status, res) = deliver(&router, &hook, &first, Some(&sign(&first, &secret))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "deferred");
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["pendingRefunds"], 1);
    // Another provider on the same site does not see Lemon Squeezy's held refunds.
    let (_, paddle) = call(
        &router,
        "PUT",
        &format!("/api/sites/{site}/integrations/paddle"),
        Some(&owner),
        Some(json!({})),
    )
    .await;
    assert_eq!(paddle["pendingRefunds"], 0, "{paddle}");

    // The sale is attributed to search and the held refund applied; retries are duplicates.
    let (status, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "recorded");
    assert_eq!(res["channel"], "search");
    let (_, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(res["status"], "duplicate");
    let (_, res) = deliver(&router, &hook, &first, Some(&sign(&first, &secret))).await;
    assert_eq!(res["status"], "duplicate", "{res}");

    // A second partial refund reports the cumulative 50.00; only the 30.00 difference is added.
    let second = refund(5000);
    let (_, res) = deliver(&router, &hook, &second, Some(&sign(&second, &secret))).await;
    assert_eq!(res["status"], "recorded", "{res}");
    let (_, res) = deliver(&router, &hook, &second, Some(&sign(&second, &secret))).await;
    assert_eq!(res["status"], "duplicate", "{res}");
    // A stale lower cumulative total delivered late adds nothing.
    let stale = refund(1000);
    let (_, res) = deliver(&router, &hook, &stale, Some(&sign(&stale, &secret))).await;
    assert_eq!(res["status"], "ignored", "{res}");

    // A renewal in another currency without hints lands in unknown; the initial invoice of a
    // subscription is ignored because its order already counted it.
    let renewal = webhook(
        "subscription_payment_success",
        true,
        json!({}),
        json!({"type": "subscription-invoices", "id": fixture_id(), "attributes": {
            "status": "paid", "billing_reason": "renewal", "currency": "EUR", "total": 1500,
            "subscription_id": 77, "created_at": Utc::now().to_rfc3339()}}),
    );
    let (_, res) = deliver(&router, &hook, &renewal, Some(&sign(&renewal, &secret))).await;
    assert_eq!(res["channel"], "unknown", "{res}");
    let initial = webhook(
        "subscription_payment_success",
        true,
        json!({}),
        json!({"type": "subscription-invoices", "id": fixture_id(), "attributes": {
            "status": "paid", "billing_reason": "initial", "currency": "EUR", "total": 1500}}),
    );
    let (_, res) = deliver(&router, &hook, &initial, Some(&sign(&initial, &secret))).await;
    assert_eq!(res["status"], "ignored", "{res}");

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
        "test mode must not inflate revenue: {report}"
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
                "EUR".into(),
                "unknown".into(),
                "conversion".into(),
                15.0,
                true
            ),
            (
                "USD".into(),
                "search".into(),
                "conversion".into(),
                120.0,
                true
            ),
            ("USD".into(), "search".into(), "refund".into(), 50.0, true)
        ]
    );
    let key: String = sqlx::query_scalar(
        "SELECT idempotency_key FROM revenue_conversions WHERE site_id=$1::uuid AND kind='conversion' AND currency='USD'",
    )
    .bind(&site)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(key, format!("test:lemonsqueezy:order:{order}"));

    // A full refund records only what remains (120.00 - 50.00).
    let full = refund(12000);
    let (_, res) = deliver(&router, &hook, &full, Some(&sign(&full, &secret))).await;
    assert_eq!(res["status"], "recorded", "{res}");
    let refunded: f64 = sqlx::query_scalar(
        "SELECT sum(amount)::float8 FROM revenue_conversions WHERE site_id=$1::uuid AND kind='refund'",
    )
    .bind(&site)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(refunded, 120.0);

    // Tenant isolation: another site's endpoint rejects this site's secret.
    let other_owner = register(&router).await;
    let other_site = create_site(&router, &other_owner).await;
    let (_, other) = call(
        &router,
        "PUT",
        &format!("/api/sites/{other_site}/integrations/lemonsqueezy"),
        Some(&other_owner),
        Some(json!({"signingSecret": signing_secret()})),
    )
    .await;
    let other_hook = other["webhookPath"].as_str().unwrap().to_owned();
    assert_ne!(other_hook, hook);
    let (status, _) = deliver(
        &router,
        &other_hook,
        &renewal,
        Some(&sign(&renewal, &secret)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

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
        "order_refunded",
        true,
        json!({}),
        json!({"type": "orders", "id": fixture_id(), "attributes": {
            "status": "refunded", "currency": "USD", "total": 100, "refunded": true,
            "refunded_amount": 100, "refunded_at": Utc::now().to_rfc3339()}}),
    );
    deliver(&router, &hook, &orphan, Some(&sign(&orphan, &secret))).await;
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["lastEventType"], "order_refunded");
    assert_eq!(res["lastStatus"], "deferred");
    assert_eq!(res["pendingRefunds"], 1);
    let (status, _) = call(&router, "DELETE", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(&router, "DELETE", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&good)).await.0,
        StatusCode::NOT_FOUND
    );
    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM revenue_pending_refunds WHERE site_id=$1::uuid AND provider='lemonsqueezy'",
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
    assert_eq!(kept, 5, "sale, three refunds and the renewal are retained");
}

/// A random signing secret with no fixed prefix.
fn signing_secret() -> String {
    Uuid::new_v4().simple().to_string()
}

/// A random numeric resource ID, as Lemon Squeezy uses.
fn fixture_id() -> String {
    (Uuid::new_v4().as_u128() % 1_000_000_000_000).to_string()
}

fn webhook(event: &str, test_mode: bool, custom: Value, data: Value) -> String {
    json!({"meta": {"event_name": event, "test_mode": test_mode, "custom_data": custom,
                    "webhook_id": Uuid::new_v4().to_string()},
           "data": data})
    .to_string()
}

fn sign(payload: &str, secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(payload.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn deliver(
    router: &Router,
    path: &str,
    body: &str,
    sig: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(sig) = sig {
        builder = builder.header("x-signature", sig);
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
