//! First-party revenue attribution: the authenticated idempotent conversion webhook and the
//! channel report. Fixtures are synthetic and every secret is generated at runtime.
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

const UA: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 Safari/605.1.15";
const IP: &str = "203.0.113.77";

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn webhook_attributes_refunds_and_reports_by_channel_and_currency() {
    let (pool, router, secret) = setup().await;
    let token = register(&router).await;
    let site = create_site(&router, &token).await;
    let key: Uuid = sqlx::query_scalar("SELECT server_write_key FROM sites WHERE id=$1::uuid")
        .bind(&site)
        .fetch_one(&pool)
        .await
        .unwrap();
    let key = key.to_string();

    // The paying visitor landed from ChatGPT; another visitor came direct and did not buy.
    let paying = derive_ids(&secret, &site, IP, UA, Utc::now()).visitor_id;
    pageview(&pool, &site, &paying, Some("chatgpt.com")).await;
    pageview(&pool, &site, "direct-visitor", None).await;

    // Authentication: no key, an unknown key, and a browser write key are all refused.
    let order = |id: &str, amount: f64, currency: &str| {
        json!({"idempotencyKey": id, "amount": amount, "currency": currency,
               "customerId": "cus_fixture", "clientIp": IP, "userAgent": UA})
    };
    let body = order("order:0001", 100.0, "USD");
    assert_eq!(post(&router, None, &body).await.0, StatusCode::UNAUTHORIZED);
    let other = Uuid::new_v4().to_string();
    assert_eq!(
        post(&router, Some(&other), &body).await.0,
        StatusCode::UNAUTHORIZED
    );
    let write_key: Uuid = sqlx::query_scalar("SELECT write_key FROM sites WHERE id=$1::uuid")
        .bind(&site)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        post(&router, Some(&write_key.to_string()), &body).await.0,
        StatusCode::UNAUTHORIZED
    );

    // Attribution is off by default: the sale is recorded with an unknown channel.
    let (status, res) = post(&router, Some(&key), &order("order:0000", 20.0, "USD")).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["channel"], "unknown");

    // Only editors can opt in; strangers cannot see the site.
    let stranger = register(&router).await;
    let toggle = format!("/api/sites/{site}/revenue-attribution");
    let (status, _) = call(
        &router,
        "PUT",
        &toggle,
        Some(&stranger),
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let viewer = register(&router).await;
    let (_, me) = call(&router, "GET", "/api/auth/me", Some(&viewer), None).await;
    sqlx::query(
        "INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2::uuid,'viewer')",
    )
    .bind(&site)
    .bind(me["id"].as_str().or(me["user"]["id"].as_str()).unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let (status, _) = call(
        &router,
        "PUT",
        &toggle,
        Some(&viewer),
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, res) = call(
        &router,
        "PUT",
        &toggle,
        Some(&token),
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["enabled"], true);

    let (status, res) = post(&router, Some(&key), &body).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["channel"], "ai");
    // Retries are idempotent; reusing a key for a different payload is a conflict.
    let (status, res) = post(&router, Some(&key), &body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["duplicate"], true);
    let (status, _) = post(&router, Some(&key), &order("order:0001", 999.0, "USD")).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Refunds inherit the sale's channel and currency and cannot exceed it.
    let refund = |id: &str, amount: f64, currency: &str, of: &str| json!({"idempotencyKey": id, "type": "refund", "amount": amount, "currency": currency, "refundOf": of});
    let (status, _) = post(
        &router,
        Some(&key),
        &refund("refund:0001", 30.0, "EUR", "order:0001"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = post(
        &router,
        Some(&key),
        &refund("refund:0001", 30.0, "USD", "order:missing"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, res) = post(
        &router,
        Some(&key),
        &refund("refund:0001", 30.0, "USD", "order:0001"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["channel"], "ai");
    let (status, _) = post(
        &router,
        Some(&key),
        &refund("refund:0002", 80.0, "USD", "order:0001"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A visitor with no recorded session, in another currency, stays unknown.
    let mut euro = order("order:0002", 15.0, "eur");
    euro["clientIp"] = json!("198.51.100.4");
    let (status, res) = post(&router, Some(&key), &euro).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["channel"], "unknown");

    // Privacy: neither the raw customer ID nor the client IP is stored.
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT row_to_json(c)::text FROM revenue_conversions c WHERE site_id=$1::uuid",
    )
    .bind(&site)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(stored
        .iter()
        .all(|row| !row.contains("cus_fixture") && !row.contains(IP)));

    sqlx::query(
        "INSERT INTO goals(site_id,name,event_name) VALUES($1::uuid,'Checkout','purchase')",
    )
    .bind(&site)
    .execute(&pool)
    .await
    .unwrap();
    // Report.
    let today = Utc::now().date_naive();
    let uri = format!("/api/sites/{site}/revenue-attribution?from={today}&to={today}");
    let (status, _) = call(&router, "GET", &uri, Some(&stranger), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, report) = call(&router, "GET", &uri, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["enabled"], true);
    assert_eq!(report["canEdit"], false);
    let (_, owner_view) = call(&router, "GET", &uri, Some(&token), None).await;
    assert_eq!(owner_view["canEdit"], true);
    assert_eq!(report["currencies"], json!(["EUR", "USD"]));
    assert_eq!(report["byCurrency"][1]["events"][0]["goal"], "Checkout");
    let row = |currency: &str, channel: &str| {
        report["byCurrency"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["currency"] == currency)
            .unwrap()["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["channel"] == channel)
            .unwrap()
            .clone()
    };
    let ai = row("USD", "ai");
    assert_eq!(ai["visitors"], 1);
    assert_eq!(ai["customers"], 1);
    assert_eq!(ai["conversions"], 1);
    assert_eq!(ai["grossRevenue"], 100.0);
    assert_eq!(ai["refunds"], 30.0);
    assert_eq!(ai["netRevenue"], 70.0);
    assert_eq!(ai["revenuePerVisitor"], 70.0);
    let direct = row("USD", "direct");
    assert_eq!(direct["visitors"], 1);
    assert_eq!(direct["conversions"], 0);
    assert_eq!(direct["revenuePerVisitor"], 0.0);
    let unknown = row("USD", "unknown");
    assert_eq!(unknown["conversions"], 1);
    assert_eq!(unknown["netRevenue"], 20.0);
    assert_eq!(unknown["visitors"], Value::Null);
    assert_eq!(unknown["revenuePerVisitor"], Value::Null);
    let eur = row("EUR", "unknown");
    assert_eq!(eur["netRevenue"], 15.0);
    assert_eq!(row("EUR", "ai")["netRevenue"], 0.0);
    let usd_total = &report["byCurrency"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["currency"] == "USD")
        .unwrap()["total"];
    assert_eq!(usd_total["netRevenue"], 90.0);
    assert_eq!(usd_total["conversions"], 2);
    // The same customer bought twice in USD; customers are counted once.
    assert_eq!(usd_total["customers"], 1);
    assert_eq!(usd_total["visitors"], 2);

    // Local midnight in Denver falls inside one UTC visitor day.
    sqlx::query("UPDATE sites SET timezone='America/Denver' WHERE id=$1::uuid")
        .bind(&site)
        .execute(&pool)
        .await
        .unwrap();
    let day = today.pred_opt().unwrap();
    let midnight = sqlx::query_scalar::<_, chrono::DateTime<Utc>>(
        "SELECT $1::date::timestamp AT TIME ZONE 'America/Denver'",
    )
    .bind(day)
    .fetch_one(&pool)
    .await
    .unwrap();
    let buyer = derive_ids(&secret, &site, IP, UA, midnight).visitor_id;
    sqlx::query("INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer_host,traffic_class)
        VALUES ($1::uuid,$2::timestamptz - interval '1 minute',$3,$3,'pageview','https://example.test/','/','google.com','human'),
               ($1::uuid,$2::timestamptz + interval '1 minute',$3,$3,'pageview','https://example.test/','/',NULL,'human')")
        .bind(&site).bind(midnight).bind(buyer).execute(&pool).await.unwrap();
    let mut sale = order("order:boundary", 42.0, "GBP");
    sale["occurredAt"] = json!(midnight + chrono::Duration::minutes(2));
    assert_eq!(
        post(&router, Some(&key), &sale).await.1["channel"],
        "search"
    );
    let (_, local) = call(
        &router,
        "GET",
        &format!("{toggle}?from={day}&to={day}"),
        Some(&viewer),
        None,
    )
    .await;
    let gbp = local["byCurrency"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["currency"] == "GBP")
        .unwrap();
    let search = gbp["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["channel"] == "search")
        .unwrap();
    assert_eq!(search["visitors"], 1);
    assert_eq!(search["revenuePerVisitor"], 42.0);
    let mut premature = refund("refund:early", 42.0, "GBP", "order:boundary");
    premature["occurredAt"] = json!(midnight);
    assert_eq!(
        post(&router, Some(&key), &premature).await.0,
        StatusCode::BAD_REQUEST
    );

    let mut late = body.clone();
    late["idempotencyKey"] = json!("early:0001");
    late["occurredAt"] = json!(Utc::now() - chrono::Duration::minutes(2));
    assert_eq!(
        post(&router, Some(&key), &late).await.1["channel"],
        "unknown"
    );
    let full = refund("refund:full", 70.0, "USD", "order:0001");
    let (a, b) = tokio::join!(
        post(&router, Some(&key), &full),
        post(&router, Some(&key), &full)
    );
    assert_eq!(a.1["id"], b.1["id"]);
    assert_ne!(a.1["duplicate"], b.1["duplicate"]);
    // Opting out stops attribution for new conversions but keeps recorded ones.
    call(
        &router,
        "PUT",
        &toggle,
        Some(&token),
        Some(json!({"enabled": false})),
    )
    .await;
    let (_, res) = post(&router, Some(&key), &order("order:0003", 5.0, "USD")).await;
    assert_eq!(res["channel"], "unknown");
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

async fn post(router: &Router, key: Option<&str>, body: &Value) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/conversions")
        .header("content-type", "application/json");
    if let Some(key) = key {
        builder = builder.header("x-slimlytics-server-key", key);
    }
    send(router, builder.body(Body::from(body.to_string())).unwrap()).await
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

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let mut request = request;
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
