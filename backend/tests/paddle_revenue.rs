//! Paddle Billing adapter for revenue attribution. Every secret key, password and fixture ID is
//! generated at runtime; fixtures are synthetic sandbox notifications, never live data.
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
const IP: &str = "198.51.100.24";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn paddle_notifications_flow_through_the_conversion_pipeline() {
    let (pool, router, identity) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let path = format!("/api/sites/{site}/integrations/paddle");

    // Off by default.
    let (status, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);

    // Permissions: strangers get 404, viewers can read status but not connect.
    let stranger = register(&router).await;
    let secret = secret_key();
    let connect = json!({"secretKey": secret, "liveMode": false});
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
    let (status, res) = call(&router, "GET", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(res["canEdit"], false);

    // API keys are refused.
    let api_key = json!({"secretKey": format!("pdl_sdbx_apikey_{}", secret_key())});
    let (status, _) = call(&router, "PUT", &path, Some(&owner), Some(api_key)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Step 1 issues the destination URL; notifications are refused until the key is pasted.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], false);
    let hook = res["webhookPath"].as_str().unwrap().to_owned();
    assert!(hook.starts_with("/api/integrations/paddle/"));
    let probe = notification("transaction.completed", json!({}));
    let now = Utc::now().timestamp();
    assert_eq!(
        deliver(&router, &hook, &probe, Some(&sign(&probe, &secret, now)))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Step 2 stores the key (encrypted) and keeps the URL.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(connect)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], true);
    assert_eq!(res["webhookPath"], hook.as_str());
    assert!(!res.to_string().contains(&secret));
    let stored: String =
        sqlx::query_scalar("SELECT secret_sealed FROM paddle_connections WHERE site_id=$1::uuid")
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

    let txn = format!("txn_{}", Uuid::new_v4().simple());
    let sale = notification(
        "transaction.completed",
        json!({"id": txn, "status": "completed", "currency_code": "USD", "origin": "web",
               "customer_id": "ctm_fixture", "billed_at": Utc::now().to_rfc3339(),
               "details": {"totals": {"total": "12000", "grand_total": "12000"}},
               "custom_data": {"slimlytics_client_ip": IP, "slimlytics_user_agent": UA}}),
    );

    // Authenticity: missing, forged, tampered, stale and unknown endpoints are rejected.
    assert_eq!(
        deliver(&router, &hook, &sale, None).await.0,
        StatusCode::BAD_REQUEST
    );
    let forged = sign(&sale, &secret_key(), now);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&forged)).await.0,
        StatusCode::BAD_REQUEST
    );
    let good = sign(&sale, &secret, now);
    let tampered = sale.replace("12000", "99999");
    assert_eq!(
        deliver(&router, &hook, &tampered, Some(&good)).await.0,
        StatusCode::BAD_REQUEST
    );
    let stale = sign(&sale, &secret, now - 3600);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&stale)).await.0,
        StatusCode::BAD_REQUEST
    );
    let unknown = format!("/api/integrations/paddle/{}/webhook", Uuid::new_v4());
    assert_eq!(
        deliver(&router, &unknown, &sale, Some(&good)).await.0,
        StatusCode::NOT_FOUND
    );
    // A Stripe-style header is not accepted by the Paddle endpoint.
    let (status, _) = deliver(&router, &hook, &sale, Some(&format!("t={now},v1=00"))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Out of order: an approved refund before its sale is held.
    let early = notification(
        "adjustment.updated",
        json!({"id": format!("adj_{}", Uuid::new_v4().simple()), "action": "refund",
               "status": "approved", "transaction_id": txn, "currency_code": "USD",
               // Exercise sub-microsecond precision even on hosts with a coarse clock.
               "created_at": (Utc::now() - chrono::Duration::days(21)).to_rfc3339(),
               "updated_at": Utc::now().format("%Y-%m-%dT%H:%M:%S.123456789Z").to_string(),
               "totals": {"total": "2000"}}),
    );
    let (status, res) = deliver(&router, &hook, &early, Some(&sign(&early, &secret, now))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "deferred");
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["pendingRefunds"], 1);
    // A Stripe connection on the same site does not see Paddle's held refunds.
    let (_, stripe) = call(
        &router,
        "PUT",
        &format!("/api/sites/{site}/integrations/stripe"),
        Some(&owner),
        Some(json!({})),
    )
    .await;
    assert_eq!(stripe["pendingRefunds"], 0, "{stripe}");

    // The sale is attributed to search and the held refund applied; retries are duplicates.
    let (status, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "recorded");
    assert_eq!(res["channel"], "search");
    let (_, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(res["status"], "duplicate");
    let (_, res) = deliver(&router, &hook, &early, Some(&sign(&early, &secret, now))).await;
    assert_eq!(res["status"], "duplicate", "{res}");

    // Later approved updates must not move the refund or hide changed amounts.
    let mut update: Value = serde_json::from_str(&early).unwrap();
    update["data"]["updated_at"] = json!((Utc::now() + chrono::Duration::seconds(2)).to_rfc3339());
    for (amount, expected) in [("2000", "duplicate"), ("2001", "rejected")] {
        update["data"]["totals"]["total"] = json!(amount);
        let body = notification("adjustment.updated", update["data"].clone());
        let (_, res) = deliver(&router, &hook, &body, Some(&sign(&body, &secret, now))).await;
        assert_eq!(res["status"], expected, "{res}");
    }

    // Pending-approval refunds are ignored; over-refunds are rejected but acknowledged.
    let pending = notification(
        "adjustment.created",
        json!({"id": format!("adj_{}", Uuid::new_v4().simple()), "action": "refund",
               "status": "pending_approval", "transaction_id": txn, "currency_code": "USD",
               "totals": {"total": "1000"}}),
    );
    let (_, res) = deliver(
        &router,
        &hook,
        &pending,
        Some(&sign(&pending, &secret, now)),
    )
    .await;
    assert_eq!(res["status"], "ignored");
    let too_much = notification(
        "adjustment.updated",
        json!({"id": format!("adj_{}", Uuid::new_v4().simple()), "action": "chargeback",
               "status": "approved", "transaction_id": txn, "currency_code": "USD",
               "totals": {"total": "500000"}}),
    );
    let (status, res) = deliver(
        &router,
        &hook,
        &too_much,
        Some(&sign(&too_much, &secret, now)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(res["status"], "rejected", "{res}");

    // Another currency without hints lands in unknown.
    let eur = notification(
        "transaction.completed",
        json!({"id": format!("txn_{}", Uuid::new_v4().simple()), "status": "completed",
               "currency_code": "EUR", "subscription_id": "sub_fixture",
               "details": {"totals": {"total": "1500"}}}),
    );
    let (_, res) = deliver(&router, &hook, &eur, Some(&sign(&eur, &secret, now))).await;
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
            ("USD".into(), "search".into(), "refund".into(), 20.0, true)
        ]
    );
    let key: String = sqlx::query_scalar(
        "SELECT idempotency_key FROM revenue_conversions WHERE site_id=$1::uuid AND kind='conversion' AND currency='USD'",
    )
    .bind(&site)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(key, format!("test:paddle:{txn}"));

    // Tenant isolation: another site's endpoint rejects this site's key.
    let other_owner = register(&router).await;
    let other_site = create_site(&router, &other_owner).await;
    let (_, other) = call(
        &router,
        "PUT",
        &format!("/api/sites/{other_site}/integrations/paddle"),
        Some(&other_owner),
        Some(json!({"secretKey": secret_key()})),
    )
    .await;
    let other_hook = other["webhookPath"].as_str().unwrap().to_owned();
    assert_ne!(other_hook, hook);
    let (status, _) = deliver(&router, &other_hook, &eur, Some(&sign(&eur, &secret, now))).await;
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
    let orphan = notification(
        "adjustment.updated",
        json!({"id": format!("adj_{}", Uuid::new_v4().simple()), "action": "refund",
               "status": "approved", "transaction_id": "txn_never_seen", "currency_code": "USD",
               "totals": {"total": "100"}}),
    );
    deliver(&router, &hook, &orphan, Some(&sign(&orphan, &secret, now))).await;
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["lastEventType"], "adjustment.updated");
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
        "SELECT count(*) FROM revenue_pending_refunds WHERE site_id=$1::uuid AND provider='paddle'",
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
    assert_eq!(kept, 3, "sale, refund and the EUR transaction are retained");
}

/// A random notification secret key with no fixed prefix.
fn secret_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn notification(kind: &str, data: Value) -> String {
    json!({"event_id": format!("evt_{}", Uuid::new_v4().simple()), "event_type": kind,
           "occurred_at": Utc::now().to_rfc3339(),
           "notification_id": format!("ntf_{}", Uuid::new_v4().simple()), "data": data})
    .to_string()
}

fn sign(payload: &str, secret: &str, ts: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{ts}:{payload}").as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("ts={ts};h1={hex}")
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
        builder = builder.header("paddle-signature", sig);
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
