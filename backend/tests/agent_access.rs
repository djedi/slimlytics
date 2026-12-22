//! Agent access (#151): new agent keys are read-only by default, limited to explicitly chosen
//! sites, revocable, and leave a redacted activity history. Keys created before site selection
//! existed keep their account-wide access. Every user, password and probe value is generated at
//! runtime against a disposable database.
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

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn agent_keys_are_read_only_site_scoped_revocable_and_audited() {
    let (router, pool) = harness().await;
    let (session, _) = register(&router).await;
    let site_a = create_site(&router, &session).await;
    let site_b = create_site(&router, &session).await;
    let (stranger, _) = register(&router).await;
    let strangers_site = create_site(&router, &stranger).await;

    // --- Creation: a site choice is required, and only the caller's own sites may be chosen. ---
    let (status, body) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &session,
        Some(json!({"name": "agent", "expiresInDays": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    for bad in [
        json!({"name": "agent", "siteIds": []}),
        json!({"name": "agent", "siteIds": [strangers_site]}),
        json!({"name": "agent", "siteIds": [Uuid::new_v4()]}),
        json!({"name": "agent", "siteIds": [site_a], "allSites": true}),
        json!({"name": "agent", "allSites": false}),
    ] {
        let (status, body) = call(
            &router,
            "POST",
            "/api/account/tokens",
            &session,
            Some(bad.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} -> {body}");
    }

    // --- Defaults: read-only scopes on exactly the chosen site. ---
    let (status, created) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &session,
        Some(json!({"name": "reader", "expiresInDays": 1, "siteIds": [site_a, site_a]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["scopes"], json!(["analytics:read", "sites:read"]));
    assert_eq!(created["siteIds"], json!([site_a]));
    assert_eq!(created["allSites"], false);
    let reader = created["token"].as_str().unwrap().to_owned();
    let reader_id = created["id"].as_str().unwrap().to_owned();

    let (_, listed) = call(&router, "GET", "/api/account/tokens", &session, None).await;
    let entry = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|token| token["id"] == reader_id.as_str())
        .unwrap();
    assert_eq!(entry["siteIds"], json!([site_a]));
    assert_eq!(entry["allSites"], false);
    assert!(entry.get("token").is_none(), "plaintext is shown only once");

    // --- REST: the chosen site works, every other site and cross-site endpoint is refused. ---
    let (status, sites) = call(&router, "GET", "/api/sites", &reader, None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = sites
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![site_a.as_str()]);
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site_a}/overview?from=2026-01-01&to=2026-01-07"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site_a}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        format!("/api/sites/{site_b}"),
        format!("/api/sites/{site_b}/overview?from=2026-01-01&to=2026-01-07"),
        format!("/api/sites/{site_b}/reports/pages"),
        format!("/api/sites/{site_b}/export.csv"),
        format!("/api/sites/{strangers_site}/overview?from=2026-01-01&to=2026-01-07"),
    ] {
        let (status, body) = call(&router, "GET", &path, &reader, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path} -> {body}");
    }
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site_b}/stream?token={reader}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for (method, path) in [
        ("GET", "/api/sites/summary".to_owned()),
        ("GET", "/api/portfolio".to_owned()),
        ("GET", "/api/portfolio/attention".to_owned()),
        (
            "GET",
            "/api/portfolio/intelligence/portfolio_overview".to_owned(),
        ),
        ("GET", "/api/account/alert-destinations".to_owned()),
    ] {
        let (status, body) = call(&router, method, &path, &reader, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} -> {body}");
    }
    // Writes need an explicit opt-in scope, even on the chosen site.
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, _) = call(
        &router,
        "POST",
        "/api/sites",
        &reader,
        Some(site_body(&domain)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &router,
        "POST",
        &format!("/api/sites/{site_a}/goals"),
        &reader,
        Some(json!({"name": "Signup", "eventName": "signup"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Keys never manage keys.
    let (status, _) = call(&router, "GET", "/api/account/tokens", &reader, None).await;
    assert!(status == StatusCode::FORBIDDEN || status == StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &reader,
        Some(json!({"name": "escalate", "allSites": true})),
    )
    .await;
    assert!(status == StatusCode::FORBIDDEN || status == StatusCode::UNAUTHORIZED);

    // --- Least-privilege opt-in: a write scope on one site still cannot touch another. ---
    let (status, writer) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &session,
        Some(
            json!({"name": "goals", "expiresInDays": 1, "siteIds": [site_a],
                    "scopes": ["sites:read", "analytics:read", "analytics:write"]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{writer}");
    let writer = writer["token"].as_str().unwrap().to_owned();
    let (status, body) = call(
        &router,
        "POST",
        &format!("/api/sites/{site_a}/goals"),
        &writer,
        Some(json!({"name": "Signup", "eventName": "signup"})),
    )
    .await;
    assert!(status.is_success(), "{status} {body}");
    let (status, _) = call(
        &router,
        "POST",
        &format!("/api/sites/{site_b}/goals"),
        &writer,
        Some(json!({"name": "Signup", "eventName": "signup"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // --- MCP: the same site boundary applies to every tool. ---
    let probe = Uuid::new_v4().simple().to_string();
    let listed = mcp(&router, &reader, "list_sites", json!({})).await;
    let ids: Vec<&str> = listed["result"]["structuredContent"]["sites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![site_a.as_str()]);
    let allowed = mcp(&router, &reader, "list_goals", json!({"siteId": site_a})).await;
    assert_eq!(allowed["result"]["isError"], false, "{allowed}");
    for (tool, arguments) in [
        ("list_goals", json!({"siteId": site_b})),
        ("tracking_setup", json!({"siteId": site_b})),
        ("marketing_brief", json!({"siteId": site_b})),
        (
            "analytics_summary",
            json!({"siteId": site_b, "from": "2026-01-01", "to": "2026-01-07", "note": probe}),
        ),
        ("portfolio_overview", json!({"siteIds": [site_a, site_b]})),
        ("setup_site", json!({"name": "x", "domain": domain})),
    ] {
        let denied = mcp(&router, &reader, tool, arguments).await;
        // Site-boundary refusals are tool errors; a missing scope is an HTTP error.
        assert!(
            denied["result"]["isError"] == true || denied["result"].is_null(),
            "{tool} should be refused: {denied}"
        );
        assert!(
            !denied.to_string().contains(&site_b) || tool == "portfolio_overview",
            "{denied}"
        );
    }
    // Without an explicit list, cross-site tools only see the key's sites.
    let overview = mcp(&router, &reader, "portfolio_overview", json!({})).await;
    assert_eq!(overview["result"]["isError"], false, "{overview}");
    let text = overview["result"]["structuredContent"].to_string();
    assert!(text.contains(&site_a) && !text.contains(&site_b), "{text}");

    // --- Activity history: per key, newest first, argument values redacted. ---
    let (status, activity) = call(
        &router,
        "GET",
        &format!("/api/account/tokens/{reader_id}/activity"),
        &session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{activity}");
    let events = activity["events"].as_array().unwrap();
    assert!(events.len() >= 10, "{activity}");
    let stored: String = sqlx::query_scalar(
        "SELECT string_agg(input::text, ',') FROM agent_audit_log WHERE api_token_id=$1::uuid",
    )
    .bind(&reader_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        !stored.contains(&probe),
        "audit must not persist argument values"
    );
    assert!(events
        .iter()
        .any(|e| e["action"] == "setup_site" && e["outcome"] == "denied"));
    let raw = activity.to_string();
    assert!(
        !raw.contains(&probe),
        "argument values must be redacted: {raw}"
    );
    assert!(!raw.contains(&reader), "the key itself is never echoed");
    assert!(events
        .iter()
        .any(|e| e["action"] == "GET /api/sites/{id}/overview"
            && e["siteId"] == site_a.as_str()
            && e["outcome"] == "allowed"));
    assert!(events
        .iter()
        .any(|e| e["action"] == "GET /api/sites/{id}/overview"
            && e["siteId"] == site_b.as_str()
            && e["outcome"] == "denied"));
    assert!(events.iter().any(|e| e["action"] == "analytics_summary"
        && e["outcome"] != "success"
        && e["argumentKeys"]
            .as_array()
            .unwrap()
            .contains(&json!("siteId"))));
    assert!(events.iter().all(|e| e.get("input").is_none()));
    // Another user's history is not visible, and keys cannot read history.
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/account/tokens/{reader_id}/activity"),
        &stranger,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/account/tokens/{reader_id}/activity"),
        &reader,
        None,
    )
    .await;
    assert!(status == StatusCode::FORBIDDEN || status == StatusCode::UNAUTHORIZED);

    // --- Revocation: immediate, and the history survives it. ---
    let (status, _) = call(
        &router,
        "DELETE",
        &format!("/api/account/tokens/{reader_id}"),
        &session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&router, "GET", "/api/sites", &reader, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, activity) = call(
        &router,
        "GET",
        &format!("/api/account/tokens/{reader_id}/activity"),
        &session,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(activity["revoked"], true);

    // --- Membership still applies: losing access to a chosen site removes it from the key. ---
    let (status, created) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &stranger,
        Some(json!({"name": "mine", "siteIds": [strangers_site]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let strangers_key = created["token"].as_str().unwrap().to_owned();
    sqlx::query("DELETE FROM site_memberships WHERE site_id=$1::uuid")
        .bind(&strangers_site)
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{strangers_site}"),
        &strangers_key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn existing_and_all_site_keys_keep_account_wide_access() {
    let (router, pool) = harness().await;
    let (session, user) = register(&router).await;
    let site_a = create_site(&router, &session).await;
    let site_b = create_site(&router, &session).await;

    // A key stored before site selection existed (no site_ids written) keeps working everywhere.
    let legacy = format!(
        "slyt_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let legacy_id: Uuid = sqlx::query_scalar(
        "INSERT INTO api_tokens(user_id,name,token_hash,token_prefix,expires_at,scopes)
         VALUES($1,'legacy',$2,$3,now()+interval '1 day',ARRAY['sites:read','analytics:read'])
         RETURNING id",
    )
    .bind(user)
    .bind(slimlytics_backend::auth::hash_api_token(&legacy))
    .bind(legacy.chars().take(12).collect::<String>())
    .fetch_one(&pool)
    .await
    .unwrap();
    let (_, listed) = call(&router, "GET", "/api/account/tokens", &session, None).await;
    let entry = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|token| token["id"] == legacy_id.to_string().as_str())
        .unwrap();
    assert_eq!(entry["allSites"], true);
    assert!(entry["siteIds"].is_null());
    for site in [&site_a, &site_b] {
        let (status, _) = call(
            &router,
            "GET",
            &format!("/api/sites/{site}/overview?from=2026-01-01&to=2026-01-07"),
            &legacy,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _) = call(
        &router,
        "GET",
        "/api/sites/summary?from=2026-01-01&to=2026-01-07",
        &legacy,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, sites) = call(&router, "GET", "/api/sites", &legacy, None).await;
    assert_eq!(sites.as_array().unwrap().len(), 2);

    // An explicit all-sites opt-in behaves the same, and may create sites with sites:write.
    let (status, created) = call(
        &router,
        "POST",
        "/api/account/tokens",
        &session,
        Some(json!({"name": "setup", "allSites": true, "scopes": ["sites:read", "sites:write"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["allSites"], true);
    assert!(created["siteIds"].is_null());
    let all = created["token"].as_str().unwrap().to_owned();
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        &router,
        "POST",
        "/api/sites",
        &all,
        Some(site_body(&domain)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Scopes still apply to account-wide keys.
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site_a}/overview?from=2026-01-01&to=2026-01-07"),
        &all,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

async fn harness() -> (Router, PgPool) {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    static MIGRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = MIGRATION.lock().await;
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        random_secret().into_bytes(),
    ));
    (router, pool)
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn site_body(domain: &str) -> Value {
    json!({"name": domain, "domain": domain, "timezone": "UTC",
           "allowed_origins": [format!("https://{domain}")]})
}

async fn register(router: &Router) -> (String, Uuid) {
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
    let token = body["token"].as_str().unwrap().to_owned();
    let (_, me) = call(router, "GET", "/api/auth/me", &token, None).await;
    (token, me["id"].as_str().unwrap().parse().unwrap())
}

async fn create_site(router: &Router, token: &str) -> String {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        token,
        Some(site_body(&domain)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn mcp(router: &Router, token: &str, name: &str, arguments: Value) -> Value {
    let (_, body) = call(
        router,
        "POST",
        "/api/mcp",
        token,
        Some(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": arguments}})),
    )
    .await;
    body
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    send(router, builder.body(body).unwrap()).await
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
