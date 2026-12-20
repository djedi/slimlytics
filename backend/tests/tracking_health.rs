//! Installation checks and collection cadence over HTTP against a disposable database.
//! Every credential is generated at runtime.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn setup() -> (Router, PgPool) {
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
    (router, pool)
}

/// A random address in 10.0.0.0/8, unique enough to avoid the global domain index.
fn private_domain() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!("10.{}.{}.{}", bytes[0], bytes[1], bytes[2].max(1))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn installation_check_refuses_private_destinations_and_enforces_access() {
    let (router, pool) = setup().await;
    let owner = register(&router).await;
    let domain = private_domain();
    let (status, site) = call(
        &router,
        "POST",
        "/api/sites",
        Some(&owner),
        json!({"name":"Private","domain":domain,"timezone":"UTC"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{site}");
    let site_id = site["id"].as_str().unwrap().to_owned();
    let check_path = format!("/api/sites/{site_id}/installation-check");

    // The site's own domain is a private address: the check refuses before connecting.
    let (status, report) = call(&router, "POST", &check_path, Some(&owner), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let checks = report["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "{report}");
    assert_eq!(checks[0]["id"], "page");
    assert_eq!(checks[0]["status"], "fail");
    assert!(
        checks[0]["summary"]
            .as_str()
            .unwrap()
            .contains("not a public address"),
        "{report}"
    );
    assert!(report["finalUrl"].is_null());
    assert_eq!(report["cadence"]["state"], "noData");

    // Only paths on the site's own domain may be requested.
    for path in [
        "//evil.example.net/",
        "https://evil.example.net/",
        "/a b",
        "/x\\y",
        "/?token=private",
    ] {
        let (status, _) = call(
            &router,
            "POST",
            &check_path,
            Some(&owner),
            json!({ "path": path }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
    // A host cannot be smuggled in through an unknown field either.
    let (status, _) = call(
        &router,
        "POST",
        &check_path,
        Some(&owner),
        json!({ "url": "https://169.254.169.254/" }),
    )
    .await;
    assert!(status.is_client_error(), "{status}");

    // Viewers can check; strangers and anonymous callers cannot see the site.
    let viewer = register(&router).await;
    let (_, me) = call(&router, "GET", "/api/auth/me", Some(&viewer), json!({})).await;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2,'viewer')")
        .bind(Uuid::parse_str(&site_id).unwrap())
        .bind(Uuid::parse_str(me["id"].as_str().unwrap()).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = call(&router, "POST", &check_path, Some(&viewer), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let stranger = register(&router).await;
    let (status, _) = call(&router, "POST", &check_path, Some(&stranger), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&router, "POST", &check_path, None, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Checks fetch a customer's website, so they are rate limited per site.
    let mut limited = false;
    for _ in 0..10 {
        let (status, _) = call(&router, "POST", &check_path, Some(&owner), json!({})).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "installation checks must be rate limited");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn collection_health_tells_a_quiet_site_from_an_outage() {
    let (router, pool) = setup().await;
    let owner = register(&router).await;
    let mut sites = Vec::new();
    for name in ["Busy", "Quiet"] {
        let domain = format!("{}.example.com", Uuid::new_v4());
        let (status, site) = call(
            &router,
            "POST",
            "/api/sites",
            Some(&owner),
            json!({"name":name,"domain":domain,"timezone":"UTC"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{site}");
        sites.push(Uuid::parse_str(site["id"].as_str().unwrap()).unwrap());
    }
    let health = |site: Uuid| {
        let router = router.clone();
        let owner = owner.clone();
        async move {
            let (status, body) = call(
                &router,
                "GET",
                &format!("/api/sites/{site}/collection-health"),
                Some(&owner),
                json!({}),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        }
    };
    assert_eq!(health(sites[0]).await["cadence"]["state"], "noData");

    // Both sites are older than the cadence window and went silent three hours ago; the busy
    // one previously sent ~2000 events in two weeks, the quiet one 20.
    for (site, events) in [(sites[0], 2000), (sites[1], 20)] {
        sqlx::query("UPDATE sites SET created_at=now()-interval '30 days' WHERE id=$1")
            .bind(site)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,url,path) \
             SELECT $1, now()-interval '3 hours'-(n * interval '1 minute' * (19000.0/$2)), \
                    'v'||n, 's'||n, 'https://example.com/', '/' \
             FROM generate_series(0,$2-1) n",
        )
        .bind(site)
        .bind(events)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO collection_health(site_id,accepted_total,last_accepted_at) \
             VALUES($1,$2,now()-interval '3 hours')",
        )
        .bind(site)
        .bind(events as i64)
        .execute(&pool)
        .await
        .unwrap();
    }
    let busy = health(sites[0]).await;
    assert_eq!(busy["cadence"]["state"], "outage", "{busy}");
    assert!(busy["cadence"]["lastEventAt"].is_string());
    // Move the entire traffic history back until only one event would
    // remain in a rolling window. Silence alone cannot imply recovery.
    sqlx::query("UPDATE events SET occurred_at=occurred_at-interval '13 days 20 hours 55 minutes' WHERE site_id=$1")
        .bind(sites[0]).execute(&pool).await.unwrap();
    sqlx::query("UPDATE collection_health SET last_accepted_at=last_accepted_at-interval '13 days 20 hours 55 minutes' WHERE site_id=$1")
        .bind(sites[0]).execute(&pool).await.unwrap();
    let aged = health(sites[0]).await;
    assert_eq!(aged["cadence"]["state"], "outage");
    assert_eq!(aged["cadence"]["windowEvents"], 2000);
    sqlx::query("UPDATE sites SET retention_days=14 WHERE id=$1")
        .bind(sites[0])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM events WHERE site_id=$1 AND occurred_at < now()-interval '14 days'")
        .bind(sites[0])
        .execute(&pool)
        .await
        .unwrap();
    let partial = health(sites[0]).await;
    assert_eq!(partial["cadence"]["state"], "delayed");
    assert!(partial["cadence"]["expectedEvents"].is_null());
    // Increasing retention cannot restore deleted events, even across multiple edits.
    for days in [30, 365] {
        sqlx::query("UPDATE sites SET retention_days=$2 WHERE id=$1")
            .bind(sites[0])
            .bind(days)
            .execute(&pool)
            .await
            .unwrap();
        let expanded = health(sites[0]).await;
        assert_eq!(expanded["cadence"]["state"], "delayed");
        assert!(expanded["cadence"]["expectedEvents"].is_null());
    }
    assert!(partial["cadence"]["summary"]
        .as_str()
        .unwrap()
        .contains("retained history"));
    assert!(!busy["cadence"]["remedies"].as_array().unwrap().is_empty());
    let quiet = health(sites[1]).await;
    assert_eq!(quiet["cadence"]["state"], "quiet", "{quiet}");
    assert!(quiet["cadence"]["remedies"].as_array().unwrap().is_empty());

    // An origin rejection after the last event turns a quiet site into an actionable warning.
    sqlx::query(
        "UPDATE collection_health SET rejected_total=1,last_rejected_at=now(),last_rejection_code='origin' WHERE site_id=$1",
    )
    .bind(sites[1])
    .execute(&pool)
    .await
    .unwrap();
    let rejecting = health(sites[1]).await;
    assert_eq!(rejecting["cadence"]["state"], "delayed", "{rejecting}");
    assert_eq!(rejecting["cadence"]["rejecting"], true);
    assert!(rejecting["cadence"]["remedies"]
        .to_string()
        .contains("allowed origins"));
}

async fn register(router: &Router) -> String {
    let email = format!("health+{}@example.com", Uuid::new_v4());
    let (status, body) = call(
        router,
        "POST",
        "/api/auth/register",
        None,
        json!({"email":email,"password":random_secret()}),
    )
    .await;
    assert!(status.is_success(), "{status}: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = if method == "GET" {
        builder.body(Body::empty()).unwrap()
    } else {
        builder.body(Body::from(body.to_string())).unwrap()
    };
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
