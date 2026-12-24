//! Opt-in aggregate heatmaps (issue #163): page eligibility, strict payloads, aggregate-only
//! storage, minimum counts, retention, opt-out and permissions. Fixtures are synthetic; secrets
//! are generated per run. Database tests require TEST_DATABASE_URL pointing to a disposable
//! PostgreSQL database.
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::{
    app,
    heatmaps::{
        displayed, normalize_page, parse_bins, COLUMNS, MAX_CELLS, MIN_COUNT, MIN_VIEWS,
        RETENTION_DAYS, ROWS,
    },
    maintenance::prune_heatmaps,
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../tracker/tests/fixtures/heatmap.json")).unwrap()
}

#[test]
fn grid_and_page_rules_match_the_tracker_fixture() {
    let fixture = fixture();
    assert_eq!(fixture["columns"], COLUMNS);
    assert_eq!(fixture["rows"], ROWS);
    for pair in fixture["eligiblePaths"].as_array().unwrap() {
        assert_eq!(
            normalize_page(pair[0].as_str().unwrap()).as_deref(),
            pair[1].as_str(),
            "{pair}"
        );
    }
    for path in fixture["refusedPaths"].as_array().unwrap() {
        assert_eq!(normalize_page(path.as_str().unwrap()), None, "{path}");
    }
    for item in fixture["alignment"].as_array().unwrap() {
        let cell =
            item["row"].as_i64().unwrap() * COLUMNS as i64 + item["column"].as_i64().unwrap();
        let bins = parse_bins(
            &json!({"viewport":item["viewport"],"clicks":cell.to_string(),"depth":item["row"]}),
        )
        .unwrap();
        assert_eq!(bins.clicks, vec![cell as i16], "{item}");
    }
}

#[test]
fn payloads_are_bins_and_nothing_else() {
    let ok = parse_bins(&json!({"viewport":"mobile","clicks":"","depth":0})).unwrap();
    assert!(ok.clicks.is_empty());
    let secret = random_secret();
    let many: Vec<String> = (0..=MAX_CELLS).map(|cell| cell.to_string()).collect();
    for bad in [
        json!({}),
        json!({"viewport":"mobile","clicks":""}),
        json!({"viewport":"mobile","depth":1}),
        json!({"viewport":"watch","clicks":"","depth":1}),
        json!({"viewport":"mobile","clicks":"200","depth":1}),
        json!({"viewport":"mobile","clicks":"-1","depth":1}),
        json!({"viewport":"mobile","clicks":"3,3","depth":1}),
        json!({"viewport":"mobile","clicks":"5,3","depth":1}),
        json!({"viewport":"mobile","clicks":"1, 2","depth":1}),
        json!({"viewport":"mobile","clicks":"+1","depth":1}),
        json!({"viewport":"mobile","clicks":[1,2],"depth":1}),
        json!({"viewport":"mobile","clicks":secret,"depth":1}),
        json!({"viewport":"mobile","clicks":"","depth":20}),
        json!({"viewport":"mobile","clicks":"","depth":1.5}),
        json!({"viewport":"mobile","clicks":"","depth":1,"text":secret}),
        json!({"viewport":"mobile","clicks":many.join(","),"depth":1}),
    ] {
        assert!(parse_bins(&bad).is_none(), "{bad}");
    }
}

#[test]
fn small_counts_are_withheld_and_the_rest_are_rounded_down() {
    assert_eq!(displayed(0), None);
    assert_eq!(displayed(MIN_COUNT - 1), None);
    assert_eq!(displayed(MIN_COUNT), Some(MIN_COUNT));
    assert_eq!(displayed(MIN_COUNT * 2 - 1), Some(MIN_COUNT));
    assert_eq!(displayed(23), Some(20));
}

#[test]
fn reading_needs_analytics_scope_and_enabling_needs_site_write() {
    use slimlytics_backend::agent::{required_scope, ANALYTICS_READ, SITES_WRITE};
    let site = Uuid::new_v4();
    assert_eq!(
        required_scope("GET", &format!("/api/sites/{site}/heatmaps")),
        ANALYTICS_READ
    );
    assert_eq!(
        required_scope("PUT", &format!("/api/sites/{site}/heatmap-pages")),
        SITES_WRITE
    );
}

// ---------------------------------------------------------------------------------------------
// Database-backed tests

const DESKTOP: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
const CRAWLER: &str = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";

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

async fn send(router: &Router, mut request: Request<Body>) -> (StatusCode, Value) {
    request.extensions_mut().insert(ConnectInfo(
        "203.0.113.63:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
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
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    send(router, builder.body(body).unwrap()).await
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

struct Fixture {
    pool: PgPool,
    router: Router,
    owner: String,
    site: Uuid,
    write_key: String,
    domain: String,
}

impl Fixture {
    async fn new() -> Self {
        let (pool, router) = setup().await;
        let owner = register(&router).await;
        let domain = format!("{}.example.test", Uuid::new_v4().simple());
        let (status, created) = call(
            &router,
            "POST",
            "/api/sites",
            Some(&owner),
            Some(json!({"name":domain,"domain":domain,"timezone":"UTC","allowedOrigins":[format!("https://{domain}")]})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        assert_eq!(created["heatmapPaths"], json!([]), "off by default");
        Self {
            site: created["id"].as_str().unwrap().parse().unwrap(),
            write_key: created["writeKey"].as_str().unwrap().to_owned(),
            pool,
            router,
            owner,
            domain,
        }
    }

    async fn enable(&self, token: &str, paths: Value) -> (StatusCode, Value) {
        let uri = format!("/api/sites/{}/heatmap-pages", self.site);
        call(
            &self.router,
            "PUT",
            &uri,
            Some(token),
            Some(json!({"paths":paths})),
        )
        .await
    }

    async fn collect(&self, ua: &str, body: Value) -> StatusCode {
        let request = Request::post(format!("/api/collect/{}", self.write_key))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, format!("https://{}", self.domain))
            .header(header::USER_AGENT, ua)
            .body(Body::from(body.to_string()))
            .unwrap();
        send(&self.router, request).await.0
    }

    fn sample(&self, path: &str, clicks: &str, depth: i32) -> Value {
        json!({"name":"$heatmap","url":format!("https://{}{path}", self.domain),
               "properties":{"viewport":"desktop","clicks":clicks,"depth":depth}})
    }

    async fn report(&self, query: &str) -> (StatusCode, Value) {
        let today = chrono::Utc::now().date_naive();
        let from = today - chrono::Duration::days(6);
        let uri = format!(
            "/api/sites/{}/heatmaps?from={from}&to={today}{query}",
            self.site
        );
        call(&self.router, "GET", &uri, Some(&self.owner), None).await
    }

    async fn stored(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM heatmap_bins WHERE site_id=$1")
            .bind(self.site)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn insert(&self, days_ago: i32, bin: i16, views: i64) {
        sqlx::query(
            "INSERT INTO heatmap_bins(site_id,day,path,viewport,kind,bin,views)
             VALUES($1,(now() AT TIME ZONE 'UTC')::date-$2,'/pricing','desktop','scroll',$3,$4)",
        )
        .bind(self.site)
        .bind(days_ago)
        .bind(bin)
        .bind(views)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    async fn member(&self, role: &str) -> String {
        let token = register(&self.router).await;
        let (_, me) = call(&self.router, "GET", "/api/auth/me", Some(&token), None).await;
        sqlx::query(
            "INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2::uuid,$3::membership_role)",
        )
        .bind(self.site)
        .bind(me["id"].as_str().or(me["user"]["id"].as_str()).unwrap())
        .bind(role)
        .execute(&self.pool)
        .await
        .unwrap();
        token
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn enabled_pages_aggregate_without_events_or_identifiers() {
    let f = Fixture::new().await;
    // Nothing is stored until the page is enabled, even though the tracker sends it.
    assert_eq!(
        f.collect(DESKTOP, f.sample("/pricing", "25", 3)).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(f.stored().await, 0);

    let (status, site) = f.enable(&f.owner, json!(["/pricing/", "/pricing"])).await;
    assert_eq!(status, StatusCode::OK, "{site}");
    assert_eq!(site["heatmapPaths"], json!(["/pricing"]));

    // MIN_VIEWS views: all click cell 25, two also click 76; half reach row 19.
    for view in 0..MIN_VIEWS {
        let clicks = if view < 2 { "25,76" } else { "25" };
        let depth = if view % 2 == 0 { 19 } else { 9 };
        let status = f
            .collect(DESKTOP, f.sample("/pricing/", clicks, depth))
            .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        if view == MIN_VIEWS - 2 {
            let (_, thin) = f.report("").await;
            assert_eq!(thin["sufficient"], false);
            assert_eq!(thin["views"], Value::Null, "the exact count is not shown");
            assert_eq!(thin["clicks"], json!([]));
            assert_eq!(thin["scroll"], json!([]));
        }
    }
    let (status, report) = f.report("&path=%2Fpricing&viewport=desktop").await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["sufficient"], true);
    assert_eq!(report["views"], MIN_VIEWS);
    assert_eq!(
        report["clicks"],
        json!([{"row":2,"column":5,"views":MIN_VIEWS}])
    );
    assert_eq!(report["clicksWithheld"], true, "cell 76 has only two views");
    let scroll = report["scroll"].as_array().unwrap();
    assert_eq!(scroll.len(), ROWS as usize);
    assert_eq!(scroll[9]["views"], MIN_VIEWS);
    assert_eq!(scroll[10]["views"], MIN_VIEWS / 2);
    assert_eq!(scroll[19]["views"], MIN_VIEWS / 2);

    // No raw event, live-stream entry or per-visitor row exists.
    for table in ["events", "stream_events"] {
        let rows: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE site_id=$1"))
                .bind(f.site)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
         WHERE table_name='heatmap_bins' ORDER BY ordinal_position",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        columns,
        ["site_id", "day", "path", "viewport", "kind", "bin", "views"]
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn ineligible_samples_are_dropped_and_malformed_ones_refused() {
    let f = Fixture::new().await;
    f.enable(&f.owner, json!(["/", "/pricing"])).await;
    let good = f.sample("/pricing", "25", 3);
    let signaled = |signal: &'static str, value: &'static str| {
        Request::post(format!("/api/collect/{}", f.write_key))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, format!("https://{}", f.domain))
            .header(header::USER_AGENT, DESKTOP)
            .header(signal, value)
            .body(Body::from(good.to_string()))
            .unwrap()
    };
    for signal in ["sec-gpc", "dnt"] {
        let request = signaled(signal, "1");
        assert_eq!(send(&f.router, request).await.0, StatusCode::ACCEPTED);
        assert_eq!(f.stored().await, 0);
    }
    let with = |key: &str, value: Value| {
        let mut body = good.clone();
        body[key] = value;
        body
    };
    let other_host = format!("https://app.{}/", f.domain);
    for (ua, body) in [
        (CRAWLER, good.clone()),
        (DESKTOP, with("webdriver", json!(true))),
        (DESKTOP, with("privacyControl", json!("gpc"))),
        (DESKTOP, f.sample("/about", "25", 3)),
        // A signed-in app on a subdomain shares "/" with the public site.
        (DESKTOP, with("url", json!(other_host))),
    ] {
        assert_eq!(
            f.collect(ua, body.clone()).await,
            StatusCode::ACCEPTED,
            "{body}"
        );
        assert_eq!(f.stored().await, 0, "{body}");
    }
    let secret = random_secret();
    for properties in [
        json!({}),
        json!({"viewport":"desktop","clicks":secret,"depth":1}),
        json!({"viewport":"desktop","clicks":"1","depth":1,"html":secret}),
    ] {
        let status = f.collect(DESKTOP, with("properties", properties)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(f.stored().await, 0);

    // Excluding the page wins, in either trailing-slash form.
    sqlx::query("UPDATE sites SET excluded_paths=ARRAY['/pricing/'] WHERE id=$1")
        .bind(f.site)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(f.collect(DESKTOP, good.clone()).await, StatusCode::ACCEPTED);
    assert_eq!(f.stored().await, 0);
    let www = format!("https://www.{}/", f.domain);
    let mut home = f.sample("/", "25", 3);
    home["url"] = json!(www);
    assert_eq!(f.collect(DESKTOP, home).await, StatusCode::ACCEPTED);
    assert_eq!(f.stored().await, 2, "www is the same public site");
    sqlx::query("UPDATE sites SET excluded_paths='{}' WHERE id=$1")
        .bind(f.site)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        send(&f.router, signaled("dnt", "0")).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(f.stored().await, 4, "DNT: 0 is not an opt-out");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn turning_a_page_off_deletes_its_data_and_stops_collection() {
    let f = Fixture::new().await;
    f.enable(&f.owner, json!(["/", "/pricing"])).await;
    f.collect(DESKTOP, f.sample("/", "1", 1)).await;
    f.collect(DESKTOP, f.sample("/pricing", "1", 1)).await;
    assert_eq!(f.stored().await, 4);

    f.enable(&f.owner, json!(["/"])).await;
    assert_eq!(f.stored().await, 2, "only the removed page is deleted");
    let (status, _) = f.report("&path=%2Fpricing").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, site) = f.enable(&f.owner, json!([])).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(site["heatmapPaths"], json!([]));
    assert_eq!(f.stored().await, 0);
    f.collect(DESKTOP, f.sample("/", "1", 1)).await;
    assert_eq!(
        f.stored().await,
        0,
        "no cached setting outlives the opt-out"
    );
    let (status, off) = f.report("").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(off["path"], Value::Null);
    assert_eq!(off["pages"], json!([]));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn retention_is_capped_and_follows_shorter_site_retention() {
    let f = Fixture::new().await;
    f.enable(&f.owner, json!(["/pricing"])).await;
    f.insert(0, 5, 40).await;
    f.insert(3, 5, 40).await;
    f.insert(5, 5, 40).await;
    f.insert(RETENTION_DAYS, 5, 40).await;
    f.insert(RETENTION_DAYS + 1, 5, 40).await;
    prune_heatmaps(&f.pool).await.unwrap();
    assert_eq!(
        f.stored().await,
        3,
        "capped even though the site keeps longer"
    );

    sqlx::query("UPDATE sites SET retention_days=3 WHERE id=$1")
        .bind(f.site)
        .execute(&f.pool)
        .await
        .unwrap();
    // Reports stop showing expired days before the hourly job deletes them.
    let (_, report) = f.report("").await;
    assert_eq!(report["views"], 40);
    assert_eq!(report["retentionDays"], 3);
    prune_heatmaps(&f.pool).await.unwrap();
    assert_eq!(f.stored().await, 1);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn only_managers_enable_pages_and_only_members_read() {
    let f = Fixture::new().await;
    let viewer = f.member("viewer").await;
    let stranger = register(&f.router).await;
    assert_eq!(
        f.enable(&viewer, json!(["/"])).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        f.enable(&stranger, json!(["/"])).await.0,
        StatusCode::NOT_FOUND
    );
    for bad in [
        json!(["/login"]),
        json!(["/blog/*"]),
        json!(["/account/orders"]),
        json!((0..21).map(|n| format!("/p{n}")).collect::<Vec<_>>()),
    ] {
        let (status, body) = f.enable(&f.owner, bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    sqlx::query("UPDATE sites SET excluded_paths=ARRAY['/private*'] WHERE id=$1")
        .bind(f.site)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        f.enable(&f.owner, json!(["/private"])).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(f.enable(&f.owner, json!(["/"])).await.0, StatusCode::OK);

    let uri = format!(
        "/api/sites/{}/heatmaps?from=2026-12-01&to=2026-12-07",
        f.site
    );
    let read = |token: Option<String>| {
        let (router, uri) = (f.router.clone(), uri.clone());
        async move { call(&router, "GET", &uri, token.as_deref(), None).await.0 }
    };
    assert_eq!(read(None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(read(Some(stranger)).await, StatusCode::NOT_FOUND);
    assert_eq!(read(Some(viewer)).await, StatusCode::OK);
    let (status, _) = f.report("&viewport=watch").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
