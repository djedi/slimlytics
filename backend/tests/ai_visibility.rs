//! AI visibility: human assistant referrals vs. assistant crawlers vs. traditional search.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn ai_visibility_separates_referrals_crawlers_and_search() {
    let (pool, router) = setup().await;
    let token = register(&router).await;
    let site = create_site(&router, &token).await;

    // Human sessions in range: (session, referrer host, utm_source, landing path, revenue, converts).
    let humans = &[
        (
            "s-gpt",
            Some("chatgpt.com"),
            None,
            "/pricing",
            Some(99.0),
            true,
        ),
        (
            "s-gpt-tag",
            None,
            Some("chatgpt.com"),
            "/docs/setup",
            None,
            false,
        ),
        (
            "s-pplx",
            Some("perplexity.ai"),
            None,
            "/blog/ai",
            None,
            false,
        ),
        ("s-deep", Some("chat.deepseek.com"), None, "/", None, false),
        ("s-goog1", Some("www.google.com"), None, "/", None, true),
        (
            "s-goog2",
            Some("www.google.co.uk"),
            None,
            "/blog/ai",
            Some(10.0),
            false,
        ),
        ("s-bing", Some("www.bing.com"), None, "/", None, false),
        ("s-direct-deep", None, None, "/blog/ai", None, false),
        ("s-direct-root", None, None, "/", None, false),
    ];
    for (session, host, source, path, revenue, converts) in humans {
        human(
            &pool, &site, session, *host, *source, path, "1 hour", "pageview", *revenue,
        )
        .await;
        // A second page view in the same session counts toward page views, not sessions.
        human(
            &pool,
            &site,
            session,
            *host,
            *source,
            "/next",
            "50 minutes",
            "pageview",
            None,
        )
        .await;
        if *converts {
            human(
                &pool,
                &site,
                session,
                None,
                None,
                "/thanks",
                "40 minutes",
                "signup",
                None,
            )
            .await;
        }
    }
    human(
        &pool,
        &site,
        "old",
        Some("claude.ai"),
        None,
        "/old",
        "14 days",
        "pageview",
        None,
    )
    .await;
    human(
        &pool, &site, "old", None, None, "/done", "12 days", "signup", None,
    )
    .await;
    sqlx::query(
        "UPDATE events SET revenue_currency=NULL WHERE site_id=$1::uuid AND revenue_amount=10",
    )
    .bind(&site)
    .execute(&pool)
    .await
    .unwrap();
    // Prior period: one Google session and one ChatGPT session, ten days ago.
    human(
        &pool,
        &site,
        "p-goog",
        Some("www.google.com"),
        None,
        "/",
        "10 days",
        "pageview",
        None,
    )
    .await;
    human(
        &pool,
        &site,
        "p-gpt",
        Some("chatgpt.com"),
        None,
        "/",
        "10 days",
        "pageview",
        None,
    )
    .await;
    human(
        &pool,
        &site,
        "carry",
        Some("grok.com"),
        None,
        "/entry",
        "7 days 1 minute",
        "pageview",
        None,
    )
    .await;
    human(
        &pool,
        &site,
        "carry",
        None,
        None,
        "/done",
        "5 minutes",
        "signup",
        Some(12.0),
    )
    .await;
    sqlx::query(
        "WITH goal AS (INSERT INTO goals(site_id,name,event_name) VALUES($1::uuid,'Signup','signup') RETURNING id)
         INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at)
         SELECT goal.id,e.id,e.site_id,e.visitor_id,e.occurred_at
         FROM goal, events e WHERE e.site_id=$1::uuid AND e.event_name='signup'",
    )
    .bind(&site)
    .execute(&pool)
    .await
    .unwrap();

    // Crawlers: ChatGPT crawls a little and refers; Claude crawls a lot and never refers.
    for (name, category, path, n) in [
        ("GPTBot", "ai-crawler", "/docs/setup", 3),
        ("OAI-SearchBot", "ai-crawler", "/pricing", 2),
        ("ChatGPT-User", "ai-crawler", "/pricing", 1),
        ("ClaudeBot", "ai-crawler", "/docs/setup", 120),
        ("Claude-User", "ai-crawler", "/blog/ai", 2),
        ("CCBot", "ai-crawler", "/", 4),
        ("Googlebot", "crawler", "/", 7),
    ] {
        for _ in 0..n {
            crawler(&pool, &site, name, category, path).await;
        }
    }

    human(
        &pool,
        &site,
        "s-gpt",
        None,
        None,
        "/prior",
        "10 days",
        "pageview",
        Some(500.0),
    )
    .await;
    human(
        &pool,
        &site,
        "s-gpt",
        None,
        None,
        "/again",
        "30 minutes",
        "signup",
        None,
    )
    .await;
    sqlx::query("INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at) SELECT g.id,e.id,e.site_id,e.visitor_id,e.occurred_at FROM events e JOIN goals g ON g.site_id=e.site_id WHERE e.site_id=$1::uuid AND e.path='/again'").bind(&site).execute(&pool).await.unwrap();
    let (status, body) = get(&router, &token, &site, 7).await;
    assert!(!body.to_string().contains("s-gpt"));
    assert_eq!(status, StatusCode::OK, "{body}");

    let platform = |name: &str| {
        body["platforms"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["platform"] == name)
            .unwrap_or_else(|| panic!("missing {name}: {body}"))
            .clone()
    };
    let names: Vec<&str> = body["platforms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["platform"].as_str().unwrap())
        .collect();
    for expected in [
        "ChatGPT",
        "Claude",
        "Perplexity",
        "Gemini",
        "Copilot",
        "Grok",
        "Other AI",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} missing from {names:?}"
        );
    }

    let gpt = platform("ChatGPT");
    assert_eq!(gpt["referrals"]["sessions"], 2);
    assert_eq!(gpt["referrals"]["priorSessions"], 1);
    assert_eq!(gpt["referrals"]["taggedWithoutReferrer"], 1);
    assert_eq!(gpt["referrals"]["pageViews"], 4);
    assert_eq!(gpt["referrals"]["conversions"], 2);
    assert_eq!(gpt["referrals"]["conversionRate"], 0.5);
    assert_eq!(gpt["referrals"]["revenue"], 99.0);
    assert_eq!(gpt["crawls"]["search"], 2);
    assert_eq!(gpt["crawls"]["training"], 3);
    assert_eq!(gpt["crawls"]["agent"], 1);
    assert_eq!(gpt["frequentCrawlsFewReferrals"], false);
    assert_eq!(gpt["topPages"][0]["path"], "/pricing");

    let claude = platform("Claude");
    assert_eq!(claude["referrals"]["priorSessions"], 1);
    assert_eq!(body["hasUnknownCurrency"], true);
    assert_eq!(body["revenueCurrencies"], json!(["USD"]));
    assert_eq!(claude["referrals"]["sessions"], 0);
    assert_eq!(claude["crawls"]["training"], 120);
    assert_eq!(claude["crawls"]["agent"], 2);
    assert_eq!(claude["frequentCrawlsFewReferrals"], true);
    assert_eq!(claude["crawledPages"][0]["path"], "/docs/setup");
    assert_eq!(platform("Perplexity")["referrals"]["sessions"], 1);
    assert_eq!(platform("Other AI")["referrals"]["sessions"], 1);

    // Traditional search, with growth against the preceding period.
    let search = body["search"].as_array().unwrap();
    let google = search.iter().find(|r| r["name"] == "Google").unwrap();
    assert_eq!(google["sessions"], 2);
    assert_eq!(google["priorSessions"], 1);
    assert_eq!(google["growth"], 1.0);
    assert_eq!(google["conversions"], 1);
    assert_eq!(google["revenue"], 10.0);
    assert_eq!(body["searchCrawls"]["Google"], 7);

    // Source comparison: AI vs search vs direct vs other.
    let kind = |k: &str| {
        body["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == k)
            .unwrap()
            .clone()
    };
    let carry = platform("Grok");
    assert_eq!(carry["referrals"]["conversions"], 1);
    assert_eq!(carry["referrals"]["pageViews"], 0);
    assert_eq!(carry["topPages"][0]["path"], "/entry");
    assert_eq!(kind("ai")["sessions"], 5);
    assert_eq!(kind("ai")["revenue"], 111.0);
    assert_eq!(kind("ai")["conversionRate"], 0.4);
    assert_eq!(kind("search")["sessions"], 3);
    assert_eq!(kind("direct")["sessions"], 2);

    // Unknowns and lost referrers are labelled, not guessed.
    assert_eq!(body["unknowns"]["unattributedAiCrawls"][0]["name"], "CCBot");
    assert_eq!(body["unknowns"]["unattributedAiCrawls"][0]["crawls"], 4);
    assert_eq!(body["unknowns"]["directDeepLinkSessions"], 1);
    assert_eq!(body["unknowns"]["otherAiReferralSessions"], 1);
    assert!(body["limits"].as_array().unwrap().len() >= 3);
    assert!(body["limits"].as_array().unwrap().iter().any(|l| l
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("citation")));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn ai_visibility_rejects_outsiders_and_bad_ranges() {
    let (_pool, router) = setup().await;
    let owner = register(&router).await;
    let outsider = register(&router).await;
    let site = create_site(&router, &owner).await;

    let (status, _) = get(&router, &outsider, &site, 7).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/sites/{site}/ai-visibility"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (status, _) = get(&router, &owner, &site, 400).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // An empty site answers with zeroes rather than an error.
    let (status, body) = get(&router, &owner, &site, 7).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["platforms"][0]["referrals"]["sessions"], 0);
}

async fn setup() -> (PgPool, Router) {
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
    (pool, router)
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

#[allow(clippy::too_many_arguments)]
async fn human(
    pool: &PgPool,
    site: &str,
    session: &str,
    host: Option<&str>,
    source: Option<&str>,
    path: &str,
    ago: &str,
    event: &str,
    revenue: Option<f64>,
) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           referrer_host,utm_source,revenue_amount,revenue_currency,traffic_class)
         VALUES($1::uuid,now()-$2::interval,$3,$3,$4,'https://example.test'||$5,$5,$6,$7,$8,
           CASE WHEN $8::numeric IS NULL THEN NULL ELSE 'USD' END,'human')",
    )
    .bind(site)
    .bind(ago)
    .bind(session)
    .bind(event)
    .bind(path)
    .bind(host)
    .bind(source)
    .bind(revenue)
    .execute(pool)
    .await
    .unwrap();
}

async fn crawler(pool: &PgPool, site: &str, name: &str, category: &str, path: &str) {
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           traffic_class,automation_name,automation_category)
         VALUES($1::uuid,now()-interval '2 hours',$2,$2,'pageview','https://example.test'||$3,$3,
           'bot',$4,$5)",
    )
    .bind(site)
    .bind(Uuid::new_v4().to_string())
    .bind(path)
    .bind(name)
    .bind(category)
    .execute(pool)
    .await
    .unwrap();
}

async fn get(router: &Router, token: &str, site: &str, days: i64) -> (StatusCode, Value) {
    let today = chrono::Utc::now().date_naive();
    let uri = format!(
        "/api/sites/{site}/ai-visibility?from={}&to={today}",
        today - chrono::Duration::days(days - 1)
    );
    call(router, "GET", &uri, Some(token), None).await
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
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
