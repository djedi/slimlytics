//! Stripe adapter for revenue attribution. Every signing secret, password and fixture ID is
//! generated at runtime; fixtures are sandbox-mode (`livemode: false`) synthetic events.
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
const IP: &str = "198.51.100.23";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn stripe_events_flow_through_the_conversion_pipeline() {
    let (pool, router, identity) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let path = format!("/api/sites/{site}/integrations/stripe");

    // Not connected by default.
    let (status, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);

    // Permissions: strangers get 404, viewers can read status but not connect.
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
    let viewer = register(&router).await;
    add_viewer(&router, &pool, &site, &viewer).await;
    let (status, _) = call(&router, "PUT", &path, Some(&viewer), Some(connect.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(&router, "GET", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(res["canEdit"], false);

    // API keys are refused: only webhook signing secrets are accepted.
    let api_key = json!({"signingSecret": format!("sk_{}", Uuid::new_v4().simple())});
    let (status, _) = call(&router, "PUT", &path, Some(&owner), Some(api_key)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Step 1 issues the endpoint URL; events are refused until the secret is pasted.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["secretConfigured"], false);
    let hook = res["webhookPath"].as_str().unwrap().to_owned();
    assert!(hook.starts_with("/api/integrations/stripe/"));
    let probe = stripe_event("invoice.paid", json!({}));
    let probe_sig = sign(&probe, &secret, Utc::now().timestamp());
    assert_eq!(
        deliver(&router, &hook, &probe, Some(&probe_sig)).await.0,
        StatusCode::BAD_REQUEST
    );

    // Step 2 stores the secret and keeps the same endpoint URL.
    let (status, res) = call(&router, "PUT", &path, Some(&owner), Some(connect)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], true);
    assert_eq!(res["secretConfigured"], true);
    assert_eq!(res["liveMode"], false);
    assert_eq!(res["webhookPath"], hook.as_str());
    // The secret is never returned or stored in plain text.
    assert!(!res.to_string().contains(&secret));
    let stored: String =
        sqlx::query_scalar("SELECT secret_sealed FROM stripe_connections WHERE site_id=$1::uuid")
            .bind(&site)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!stored.contains(&secret));

    // Attribution on; the buyer landed from search today.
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

    let pi = format!("pi_{}", Uuid::new_v4().simple());
    let sale = stripe_event(
        "checkout.session.completed",
        json!({"mode": "payment", "payment_status": "paid", "payment_intent": pi,
               "amount_total": 12000, "currency": "usd", "customer": "cus_fixture",
               "metadata": {"slimlytics_client_ip": IP, "slimlytics_user_agent": UA}}),
    );

    // Authenticity: missing, wrong-secret, tampered and stale signatures are rejected.
    let now = Utc::now().timestamp();
    assert_eq!(
        deliver(&router, &hook, &sale, None).await.0,
        StatusCode::BAD_REQUEST
    );
    let forged = sign(&sale, &signing_secret(), now);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&forged)).await.0,
        StatusCode::BAD_REQUEST
    );
    let tampered = sale.replace("12000", "99999");
    let good = sign(&sale, &secret, now);
    assert_eq!(
        deliver(&router, &hook, &tampered, Some(&good)).await.0,
        StatusCode::BAD_REQUEST
    );
    let stale = sign(&sale, &secret, now - 3600);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&stale)).await.0,
        StatusCode::BAD_REQUEST
    );
    let unknown = format!("/api/integrations/stripe/{}/webhook", Uuid::new_v4());
    assert_eq!(
        deliver(&router, &unknown, &sale, Some(&good)).await.0,
        StatusCode::NOT_FOUND
    );

    // Out of order: a refund arrives before its sale and is held, not dropped.
    let early_refund = stripe_event(
        "refund.created",
        json!({"id": format!("re_{}", Uuid::new_v4().simple()), "status": "succeeded",
               "payment_intent": pi, "amount": 2000, "currency": "usd", "created": now - 10}),
    );
    let (status, res) = deliver(
        &router,
        &hook,
        &early_refund,
        Some(&sign(&early_refund, &secret, now)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "deferred");
    let secret = signing_secret();
    let (_, rotated) = call(
        &router,
        "PUT",
        &path,
        Some(&owner),
        Some(json!({"signingSecret": secret})),
    )
    .await;
    assert_eq!(rotated["webhookPath"], hook);
    assert_eq!(rotated["pendingRefunds"], 1);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&good)).await.0,
        StatusCode::BAD_REQUEST
    );
    let good = sign(&sale, &secret, now);

    // The sale is attributed to search, and the held refund is applied with it.
    let (status, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "recorded");
    assert_eq!(res["channel"], "search");
    let (_, retry) = deliver(
        &router,
        &hook,
        &early_refund,
        Some(&sign(&early_refund, &secret, now)),
    )
    .await;
    assert_eq!(retry["status"], "duplicate", "{retry}");
    let (_, view) = call(&router, "GET", &path, Some(&viewer), None).await;
    assert!(view["webhookPath"].is_null());
    // Stripe retries are idempotent.
    let (status, res) = deliver(&router, &hook, &sale, Some(&good)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(res["status"], "duplicate");

    // A second refund in time order, and one that would exceed the sale is rejected but
    // acknowledged so Stripe does not retry forever.
    let refund = stripe_event(
        "refund.updated",
        json!({"id": format!("re_{}", Uuid::new_v4().simple()), "status": "succeeded",
               "payment_intent": pi, "amount": 1000, "currency": "usd", "created": now}),
    );
    let (_, res) = deliver(&router, &hook, &refund, Some(&sign(&refund, &secret, now))).await;
    assert_eq!(res["status"], "recorded", "{res}");
    let too_much = stripe_event(
        "refund.created",
        json!({"id": format!("re_{}", Uuid::new_v4().simple()), "status": "succeeded",
               "payment_intent": pi, "amount": 500000, "currency": "usd", "created": now}),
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

    // Another currency, without attribution hints, lands in Unknown.
    let eur = stripe_event(
        "invoice.paid",
        json!({"id": format!("in_{}", Uuid::new_v4().simple()), "amount_paid": 1500,
               "currency": "eur", "customer": "cus_other"}),
    );
    let (_, res) = deliver(&router, &hook, &eur, Some(&sign(&eur, &secret, now))).await;
    assert_eq!(res["channel"], "unknown", "{res}");

    // Live events are ignored by a sandbox connection.
    let live = stripe_event(
        "invoice.paid",
        json!({"id": "in_live", "amount_paid": 1, "currency": "usd"}),
    )
    .replace("\"livemode\":false", "\"livemode\":true");
    let (_, res) = deliver(&router, &hook, &live, Some(&sign(&live, &secret, now))).await;
    assert_eq!(res["status"], "ignored");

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
    let totals: Vec<(String,String,String,f64)> = sqlx::query_as("SELECT trim(currency),channel,kind,sum(amount)::float8 FROM revenue_conversions WHERE site_id=$1::uuid GROUP BY currency,channel,kind ORDER BY currency,kind").bind(&site).fetch_all(&pool).await.unwrap();
    assert_eq!(
        totals,
        vec![
            ("EUR".into(), "unknown".into(), "conversion".into(), 15.0),
            ("USD".into(), "search".into(), "conversion".into(), 120.0),
            ("USD".into(), "search".into(), "refund".into(), 30.0)
        ]
    );

    // Tenant isolation: another site's connection cannot accept this site's secret.
    let other_owner = register(&router).await;
    let other_site = create_site(&router, &other_owner).await;
    let other_secret = signing_secret();
    let (_, other) = call(
        &router,
        "PUT",
        &format!("/api/sites/{other_site}/integrations/stripe"),
        Some(&other_owner),
        Some(json!({"signingSecret": other_secret})),
    )
    .await;
    let other_hook = other["webhookPath"].as_str().unwrap().to_owned();
    assert_ne!(other_hook, hook);
    let (status, _) = deliver(&router, &other_hook, &eur, Some(&sign(&eur, &secret, now))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let other_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM revenue_conversions WHERE site_id=$1::uuid")
            .bind(&other_site)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(other_count, 0);

    // Status reflects activity; disconnect stops accepting events but keeps history.
    let (_, res) = call(&router, "GET", &path, Some(&owner), None).await;
    assert_eq!(res["lastEventType"], "invoice.paid");
    assert!(res["lastEventAt"].is_string());
    assert_eq!(res["pendingRefunds"], 0);
    let (status, _) = call(&router, "DELETE", &path, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(&router, "DELETE", &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["connected"], false);
    assert_eq!(
        deliver(&router, &hook, &sale, Some(&good)).await.0,
        StatusCode::NOT_FOUND
    );
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM revenue_conversions WHERE site_id=$1::uuid")
            .bind(&site)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        kept, 4,
        "sale, two refunds and the EUR invoice are retained"
    );
}

fn signing_secret() -> String {
    format!(
        "whsec_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

fn stripe_event(kind: &str, object: Value) -> String {
    json!({"id": format!("evt_{}", Uuid::new_v4().simple()), "object": "event", "type": kind,
           "livemode": false, "created": Utc::now().timestamp(), "data": {"object": object}})
    .to_string()
}

fn sign(payload: &str, secret: &str, t: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{t}.{payload}").as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={t},v1={hex}")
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
        builder = builder.header("stripe-signature", sig);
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
