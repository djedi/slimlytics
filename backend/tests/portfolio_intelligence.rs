//! Contract tests for compact portfolio intelligence (#150): the same nine tools over the REST
//! API (`GET /api/portfolio/intelligence/{tool}`) and MCP (`tools/call`), with identical
//! envelopes, bounded results, coverage, evidence links, alert summaries and scope checks.
//!
//! Requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database. Every password,
//! signing secret and token is generated at runtime.
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{Duration, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

const TOOLS: [&str; 9] = [
    "portfolio_overview",
    "portfolio_attention",
    "seo_opportunities",
    "content_decay",
    "traffic_changes",
    "conversion_opportunities",
    "tracking_health",
    "ai_visibility",
    "weekly_briefing",
];

fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn setup() -> (Router, PgPool) {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let router = app(AppState::new(pool.clone(), secret(), secret().into_bytes()));
    (router, pool)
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

fn request(method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn get(router: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    send(router, request("GET", uri, token, None)).await
}

/// Returns (session JWT, user id).
async fn register(router: &Router, pool: &PgPool) -> (String, Uuid) {
    let email = format!("intel+{}@example.com", Uuid::new_v4());
    let (status, body) = send(
        router,
        request(
            "POST",
            "/api/auth/register",
            None,
            Some(json!({"email": email, "password": secret()})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let user = sqlx::query_scalar("SELECT id FROM users WHERE email=$1")
        .bind(&email)
        .fetch_one(pool)
        .await
        .unwrap();
    (body["token"].as_str().unwrap().to_owned(), user)
}

async fn token(router: &Router, session: &str, scopes: Value) -> String {
    let (status, body) = send(
        router,
        request(
            "POST",
            "/api/account/tokens",
            Some(session),
            Some(json!({"name": "intel", "expiresInDays": 1, "allSites": true, "scopes": scopes})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn create_site(router: &Router, session: &str, name: &str) -> Uuid {
    let domain = format!("intel-{}.example.com", Uuid::new_v4().simple());
    let (status, body) = send(
        router,
        request(
            "POST",
            "/api/sites",
            Some(session),
            Some(json!({"name": name, "domain": domain, "timezone": "UTC",
                        "allowed_origins": [format!("https://{domain}")], "retention_days": 365})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().parse().unwrap()
}

async fn age(pool: &PgPool, site: Uuid) {
    sqlx::query(
        "UPDATE sites SET created_at=now()-interval '60 days',
           tracking_history_start=now()-interval '60 days' WHERE id=$1",
    )
    .bind(site)
    .execute(pool)
    .await
    .unwrap();
}

async fn pageviews(pool: &PgPool, site: Uuid, days_ago: i64, count: usize, referrer: Option<&str>) {
    let at = Utc::now() - Duration::days(days_ago);
    for _ in 0..count {
        let visitor = Uuid::new_v4().simple().to_string();
        sqlx::query(
            "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer_host,device_type)
             VALUES($1,$2,$3,$3,'pageview','https://example.test/','/',$4,'desktop')",
        )
        .bind(site)
        .bind(at)
        .bind(&visitor)
        .bind(referrer)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn mcp(router: &Router, token: &str, name: &str, arguments: Value) -> Value {
    let (status, body) = send(
        router,
        request(
            "POST",
            "/api/mcp",
            Some(token),
            Some(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
                        "params": {"name": name, "arguments": arguments}})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["result"].clone()
}

/// The fields every tool returns, whatever its subject.
fn assert_envelope(tool: &str, body: &Value, limit: usize) {
    assert_eq!(body["tool"], tool, "{body}");
    assert_eq!(body["schemaVersion"], 1, "{body}");
    assert!(body["generatedAt"].is_string(), "{body}");
    assert!(body["period"]["days"].is_i64(), "{body}");
    let coverage = &body["coverage"];
    assert!(coverage["sitesInScope"].is_u64(), "{body}");
    assert!(coverage["sitesChecked"].is_u64(), "{body}");
    assert!(coverage["partial"].is_array(), "{body}");
    assert!(body["alerts"]["firing"].is_u64(), "{body}");
    assert!(body["alerts"]["unread"].is_u64(), "{body}");
    assert!(
        body["alerts"]["items"].as_array().unwrap().len() <= 10,
        "{body}"
    );
    let items = body["items"].as_array().expect("items");
    assert!(items.len() <= limit, "{tool}: {body}");
    assert!(body["totalItems"].as_u64().unwrap() >= items.len() as u64);
    assert_eq!(
        body["truncated"],
        body["totalItems"].as_u64().unwrap() > items.len() as u64
    );
    for item in items {
        assert!(item["siteId"].is_string(), "{tool}: {item}");
        let links = &item["links"];
        assert!(
            links["dashboard"].as_str().unwrap().contains("/app/"),
            "{tool}: {item}"
        );
        assert!(
            links["api"].as_str().unwrap().starts_with("/api/"),
            "{tool}: {item}"
        );
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn portfolio_intelligence_is_equivalent_over_api_and_mcp() {
    let (router, pool) = setup().await;
    let (alice, alice_id) = register(&router, &pool).await;
    let (bob, _) = register(&router, &pool).await;
    let shop = create_site(&router, &alice, "Shop").await;
    let blog = create_site(&router, &alice, "Blog").await;
    let foreign = create_site(&router, &bob, "Foreign").await;
    for site in [shop, blog, foreign] {
        age(&pool, site).await;
    }
    // Shop's traffic collapses and gains a new referrer; Blog is steady; Bob's site is private.
    pageviews(&pool, shop, 10, 200, None).await;
    pageviews(&pool, shop, 2, 40, Some("news.example")).await;
    pageviews(&pool, blog, 10, 30, None).await;
    pageviews(&pool, blog, 2, 30, None).await;
    sqlx::query("INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,device_type)
        SELECT $1,now()-n*interval '1 day','custom-only','custom-only','signup','https://example.test/','/','desktop' FROM (VALUES (2),(10)) AS t(n)")
        .bind(blog).execute(&pool).await.unwrap();
    pageviews(&pool, foreign, 2, 300, Some("secret-partner.example")).await;
    // A firing alert on Shop, and an unread notification for it.
    let rule: Uuid = sqlx::query_scalar(
        "INSERT INTO alert_rules(user_id,site_id,kind,enabled,threshold,cooldown_minutes)
         VALUES($1,$2,'trafficDrop',true,50,60) RETURNING id",
    )
    .bind(alice_id)
    .bind(shop)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO alert_states(rule_id,status,episode,subject,last_value,last_triggered_at)
         VALUES($1,'firing',1,'Visitors',-80,now()-interval '1 hour')",
    )
    .bind(rule)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO alert_notifications(rule_id,user_id,site_id,kind,transition,dedupe_key,channel,payload,status)
         VALUES($1,$2,$3,'trafficDrop','triggered',$4,'inApp','{}'::jsonb,'delivered')",
    )
    .bind(rule)
    .bind(alice_id)
    .bind(shop)
    .bind(format!("intel:{}", Uuid::new_v4()))
    .execute(&pool)
    .await
    .unwrap();

    let reader = token(&router, &alice, json!(["analytics:read"])).await;
    let sites_only = token(&router, &alice, json!(["sites:read"])).await;

    // tools/list advertises every tool with a bounded input schema and read-only annotations.
    let (_, listed) = send(
        &router,
        request(
            "POST",
            "/api/mcp",
            Some(&reader),
            Some(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})),
        ),
    )
    .await;
    for tool in TOOLS {
        let entry = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} missing from tools/list"));
        assert_eq!(entry["annotations"]["readOnlyHint"], true, "{tool}");
        assert_eq!(entry["inputSchema"]["properties"]["limit"]["maximum"], 50);
        assert_eq!(entry["inputSchema"]["additionalProperties"], false);
    }

    for tool in TOOLS {
        let path = format!("/api/portfolio/intelligence/{tool}?days=7&limit=5");
        let (status, api) = get(&router, &path, Some(&reader)).await;
        assert_eq!(status, StatusCode::OK, "{tool}: {api}");
        assert_envelope(tool, &api, 5);
        let result = mcp(&router, &reader, tool, json!({"days": 7, "limit": 5})).await;
        assert_eq!(result["isError"], false, "{tool}: {result}");
        let structured = &result["structuredContent"];
        assert_envelope(tool, structured, 5);
        // Equivalent: same items and coverage over both transports.
        assert_eq!(api["items"], structured["items"], "{tool}");
        assert_eq!(api["coverage"], structured["coverage"], "{tool}");
        assert_eq!(api["alerts"], structured["alerts"], "{tool}");
        // Only Alice's sites, never Bob's, and no visitor identifiers or foreign referrers.
        let text = api.to_string();
        assert!(!text.contains(&foreign.to_string()), "{tool}: {text}");
        assert!(!text.contains("secret-partner.example"), "{tool}");
        assert!(
            !text.contains("visitorId") && !text.contains("visitor_id"),
            "{tool}"
        );
        assert_eq!(api["coverage"]["sitesInScope"], 2, "{tool}: {api}");

        // Scope checks are equivalent: no analytics:read means no data on either transport.
        let (status, _) = get(&router, &path, Some(&sites_only)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{tool}");
        let (status, denied) = send(&router, request("POST", "/api/mcp", Some(&sites_only), Some(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":tool,"arguments":{}}})))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{tool}: {denied}");
        assert!(denied["structuredContent"]["items"].is_null());
    }

    let (_, weekly) = get(
        &router,
        &format!("/api/portfolio/intelligence/weekly_briefing?days=28&siteIds={blog}"),
        Some(&reader),
    )
    .await;
    assert_eq!(weekly["period"]["days"], 7);
    assert_eq!(weekly["items"][0]["siteId"], json!(blog));
    assert!(!weekly.to_string().contains("Shop"));

    // Alert summaries name the firing rule.
    let (_, overview) = get(
        &router,
        "/api/portfolio/intelligence/portfolio_overview",
        Some(&reader),
    )
    .await;
    assert_eq!(overview["alerts"]["firing"], 1, "{overview}");
    assert_eq!(overview["alerts"]["unread"], 1, "{overview}");
    assert_eq!(overview["alerts"]["items"][0]["siteId"], json!(shop));
    assert_eq!(overview["alerts"]["items"][0]["kind"], "trafficDrop");
    // The overview reports both sites with current and previous visitors.
    let shop_row = overview["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["siteId"] == json!(shop))
        .unwrap()
        .clone();
    assert_eq!(shop_row["visitors"], 40, "{shop_row}");
    assert_eq!(shop_row["previousVisitors"], 200, "{shop_row}");
    assert_eq!(shop_row["firingAlerts"], 1, "{shop_row}");

    // Traffic changes carry the attention evidence for the collapse and new referrer.
    let (_, changes) = get(
        &router,
        "/api/portfolio/intelligence/traffic_changes?days=7",
        Some(&reader),
    )
    .await;
    let kinds: Vec<&str> = changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"unusualTraffic"), "{changes}");
    assert!(kinds.contains(&"newReferral"), "{changes}");
    assert!(changes["items"][0]["evidence"].is_object());

    // Tracking health lists every site in scope.
    let (_, health) = get(
        &router,
        "/api/portfolio/intelligence/tracking_health",
        Some(&reader),
    )
    .await;
    assert_eq!(health["totalItems"], 2, "{health}");

    // SEO without a connected search engine is coverage, not an error.
    let (_, seo) = get(
        &router,
        "/api/portfolio/intelligence/seo_opportunities",
        Some(&reader),
    )
    .await;
    assert_eq!(
        seo["coverage"]["partial"].as_array().unwrap().len(),
        2,
        "{seo}"
    );
    assert_eq!(seo["coverage"]["partial"][0]["reason"], "notConnected");

    // Bounding: limit=1 keeps one item and says the rest were truncated.
    let (_, bounded) = get(
        &router,
        "/api/portfolio/intelligence/tracking_health?limit=1",
        Some(&reader),
    )
    .await;
    assert_eq!(bounded["items"].as_array().unwrap().len(), 1);
    assert_eq!(bounded["truncated"], true);
    assert_eq!(bounded["totalItems"], 2);

    // Narrowing to one site narrows coverage, items and alerts.
    let (status, narrowed) = get(
        &router,
        &format!("/api/portfolio/intelligence/portfolio_overview?siteIds={blog}"),
        Some(&reader),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{narrowed}");
    assert_eq!(narrowed["coverage"]["sitesInScope"], 1);
    assert_eq!(narrowed["alerts"]["firing"], 0);
    for row in [&weekly["items"][0], &narrowed["items"][0]] {
        assert_eq!(row["visitors"], 31);
        assert_eq!(row["previousVisitors"], 31);
    }
    assert_eq!(narrowed["items"][0]["pageViews"], 30);
    assert_eq!(narrowed["items"][0]["previousPageViews"], 30);
    let mcp_narrowed = mcp(
        &router,
        &reader,
        "portfolio_overview",
        json!({"siteIds": [blog.to_string()]}),
    )
    .await;
    assert_eq!(
        mcp_narrowed["structuredContent"]["items"], narrowed["items"],
        "{mcp_narrowed}"
    );

    // A foreign or unknown site is not found on both transports, without revealing which.
    for site in [foreign, Uuid::new_v4()] {
        let (status, _) = get(
            &router,
            &format!("/api/portfolio/intelligence/portfolio_overview?siteIds={shop},{site}"),
            Some(&reader),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let denied = mcp(
            &router,
            &reader,
            "portfolio_overview",
            json!({"siteIds": [site.to_string()]}),
        )
        .await;
        assert_eq!(denied["isError"], true);
    }

    // Invalid inputs fail identically.
    for query in ["days=3", "limit=0", "limit=51", "siteIds=nope", "unknown=1"] {
        let (status, _) = get(
            &router,
            &format!("/api/portfolio/intelligence/portfolio_overview?{query}"),
            Some(&reader),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    for arguments in [
        json!({"days": 3}),
        json!({"limit": 0}),
        json!({"limit": 51}),
        json!({"siteIds": ["nope"]}),
        json!({"unknown": 1}),
    ] {
        let result = mcp(&router, &reader, "portfolio_overview", arguments.clone()).await;
        assert_eq!(result["isError"], true, "{arguments}");
    }
    let (status, _) = get(
        &router,
        "/api/portfolio/intelligence/not_a_tool",
        Some(&reader),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = get(
        &router,
        "/api/portfolio/intelligence/portfolio_overview",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A user without sites gets complete, empty answers.
    let (carol, _) = register(&router, &pool).await;
    for tool in TOOLS {
        let (status, body) = get(
            &router,
            &format!("/api/portfolio/intelligence/{tool}"),
            Some(&carol),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{tool}: {body}");
        assert_eq!(body["items"], json!([]), "{tool}");
        assert_eq!(body["coverage"]["sitesInScope"], 0, "{tool}");
    }
}
