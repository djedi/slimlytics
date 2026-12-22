//! MCP analytics reports: what an agent reads back over `tools/call`.
//! Requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database.
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use slimlytics_backend::bing_webmaster::BingConfig;
use slimlytics_backend::enrichment::AsnDb;
use slimlytics_backend::search_console::SearchConsoleConfig;
use slimlytics_backend::{app, AppState};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

struct Harness {
    router: Router,
    pool: PgPool,
    session: String,
    token: String,
    user: Uuid,
    site: Uuid,
}

fn json_request(method: &str, uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

async fn body_json(body: Body) -> Value {
    serde_json::from_slice(&to_bytes(body, usize::MAX).await.unwrap()).unwrap()
}

async fn pool() -> PgPool {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    pool
}

/// A registered owner with an analytics token and one site in `timezone`.
async fn harness_with(state: impl FnOnce(PgPool) -> AppState, timezone: &str) -> Harness {
    let pool = pool().await;
    let router = app(state(pool.clone()));
    let email = format!("reports+{}@example.com", Uuid::new_v4());
    let register = router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/auth/register",
            None,
            json!({"email":email,"password":"long-enough-password"}),
        ))
        .await
        .unwrap();
    assert_eq!(register.status(), StatusCode::CREATED);
    let session = body_json(register.into_body()).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let minted = router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/account/tokens",
            Some(&session),
            json!({"name":"reports agent","expiresInDays":1,"allSites":true,
                   "scopes":["sites:read","sites:write","analytics:read","analytics:write","integrations:read","integrations:write"]}),
        ))
        .await
        .unwrap();
    assert_eq!(minted.status(), StatusCode::CREATED);
    let token = body_json(minted.into_body()).await["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let domain = format!("reports-{}.example.com", Uuid::new_v4().simple());
    let created = router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/sites",
            Some(&token),
            json!({"name":"Reports","domain":domain,"timezone":timezone,
                   "allowed_origins":[format!("https://{domain}")],"retention_days":365}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let site: Uuid = body_json(created.into_body()).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let user = sqlx::query_scalar("SELECT id FROM users WHERE email=$1")
        .bind(&email)
        .fetch_one(&pool)
        .await
        .unwrap();
    Harness {
        router,
        pool,
        session,
        token,
        user,
        site,
    }
}

fn plain_state(pool: PgPool) -> AppState {
    AppState::new(
        pool,
        "01234567890123456789012345678901".into(),
        b"abcdefghijklmnopqrstuvwxyz012345".to_vec(),
    )
}

impl Harness {
    /// A fresh API token with only `scopes`.
    async fn token_with(&self, scopes: Value) -> String {
        let minted = self
            .router
            .clone()
            .oneshot(json_request(
                "POST",
                "/api/account/tokens",
                Some(&self.session),
                json!({"name":"scoped","expiresInDays":1,"allSites":true,"scopes":scopes}),
            ))
            .await
            .unwrap();
        assert_eq!(minted.status(), StatusCode::CREATED);
        body_json(minted.into_body()).await["token"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// `tools/call` result's structured content; panics on a protocol or tool error.
    async fn call(&self, name: &str, arguments: Value) -> Value {
        let body = self.call_raw(name, arguments).await;
        assert!(body["error"].is_null(), "{name} failed: {body}");
        assert_eq!(body["result"]["isError"], false, "{name} failed: {body}");
        body["result"]["structuredContent"].clone()
    }

    async fn call_raw(&self, name: &str, arguments: Value) -> Value {
        let response = self
            .router
            .clone()
            .oneshot(json_request(
                "POST",
                "/api/mcp",
                Some(&self.token),
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                       "params":{"name":name,"arguments":arguments}}),
            ))
            .await
            .unwrap();
        body_json(response.into_body()).await
    }
}

/// One stored event; fields left `None` use the column default (or NULL).
#[derive(Clone, Default)]
struct Ev {
    at: &'static str,
    visitor: &'static str,
    session: Option<&'static str>,
    name: Option<&'static str>,
    path: &'static str,
    host: Option<&'static str>,
    referrer_host: Option<&'static str>,
    utm_source: Option<&'static str>,
    utm_medium: Option<&'static str>,
    utm_campaign: Option<&'static str>,
    country: Option<&'static str>,
    class: Option<&'static str>,
    properties: Option<Value>,
}

impl Harness {
    async fn insert(&self, events: &[Ev]) {
        for event in events {
            let host = event.host.unwrap_or("example.com");
            sqlx::query(
                "INSERT INTO events(
                   site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer_host,
                   utm_source,utm_medium,country_code,traffic_class,properties,utm_campaign
                 ) VALUES($1,$2::timestamptz,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::traffic_class,$13,$14)",
            )
            .bind(self.site)
            .bind(event.at)
            .bind(event.visitor)
            .bind(event.session.unwrap_or(event.visitor))
            .bind(event.name.unwrap_or("pageview"))
            .bind(format!("https://{host}{}", event.path))
            .bind(event.path)
            .bind(event.referrer_host)
            .bind(event.utm_source)
            .bind(event.utm_medium)
            .bind(event.country)
            .bind(event.class.unwrap_or("human"))
            .bind(event.properties.clone().unwrap_or_else(|| json!({})))
            .bind(event.utm_campaign)
            .execute(&self.pool)
            .await
            .unwrap();
        }
    }
}

fn rows_by_value(report: &Value) -> std::collections::BTreeMap<String, (i64, i64)> {
    report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                (
                    row["views"].as_i64().unwrap(),
                    row["visitors"].as_i64().unwrap(),
                ),
            )
        })
        .collect()
}

fn google_config() -> SearchConsoleConfig {
    SearchConsoleConfig {
        client_id: "client".into(),
        client_secret: "secret".into(),
        redirect_uri: "https://app.example/callback".into(),
        return_uri: "https://app.example/app".into(),
        encryption_key: [1_u8; 32],
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn search_console_report_says_why_it_has_no_rows() {
    let h = harness_with(
        |pool| plain_state(pool).with_search_console(google_config()),
        "UTC",
    )
    .await;
    let range = json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08"});
    let report = h.call("search_console_report", range.clone()).await;
    assert_eq!(report["status"], "not_connected", "{report}");
    assert!(report["statusMessage"]
        .as_str()
        .unwrap()
        .contains("Connect"));
    assert_eq!(report["rows"], json!([]));

    sqlx::query(
        "INSERT INTO search_console_integrations(site_id,refresh_token_encrypted,connected_by)
         VALUES($1,'x',$2)",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    let report = h.call("search_console_report", range.clone()).await;
    assert_eq!(report["status"], "no_property", "{report}");

    sqlx::query(
        "UPDATE search_console_integrations SET property_url='sc-domain:example.com'
         WHERE site_id=$1",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let report = h.call("search_console_report", range.clone()).await;
    assert_eq!(report["status"], "sync_pending", "{report}");
    assert_eq!(report["propertyUrl"], "sc-domain:example.com");
    assert!(report["lastSyncedAt"].is_null());

    sqlx::query(
        "UPDATE search_console_integrations SET last_synced_at=now(),last_error='quota exceeded'
         WHERE site_id=$1",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let report = h.call("search_console_report", range.clone()).await;
    assert_eq!(report["status"], "error", "{report}");
    assert_eq!(report["lastError"], "quota exceeded");
    assert!(report["lastSyncedAt"].is_string());

    sqlx::query("UPDATE search_console_integrations SET last_error=NULL WHERE site_id=$1")
        .bind(h.site)
        .execute(&h.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO search_console_metrics(
           site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
         ) VALUES($1,'2026-09-20','budget app','https://example.com/','usa','DESKTOP',3,40,0.075,6)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    // Synced, but the cached data lies outside the requested dates: say so.
    let report = h.call("search_console_report", range.clone()).await;
    assert_eq!(report["status"], "ok", "{report}");
    assert_eq!(report["rows"], json!([]));
    assert_eq!(report["cachedRange"]["from"], "2026-09-20", "{report}");
    assert_eq!(report["cachedRange"]["through"], "2026-09-20");
    assert!(report["statusMessage"]
        .as_str()
        .unwrap()
        .contains("2026-09-20"));

    let report = h
        .call(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-09-01","to":"2026-09-30"}),
        )
        .await;
    assert_eq!(report["status"], "ok");
    assert_eq!(report["rows"][0]["value"], "budget app", "{report}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn search_reports_say_when_the_deployment_has_no_integration() {
    let h = harness_with(plain_state, "UTC").await;
    let range = json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08"});
    let google = h.call("search_console_report", range.clone()).await;
    assert_eq!(google["status"], "not_configured", "{google}");
    let bing = h.call("bing_webmaster_report", range).await;
    assert_eq!(bing["status"], "not_configured", "{bing}");
    assert!(bing["statusMessage"].as_str().unwrap().contains("Bing"));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn a_failed_manual_sync_is_reported_as_an_error() {
    let h = harness_with(
        |pool| plain_state(pool).with_search_console(google_config()),
        "UTC",
    )
    .await;
    // A stored token that cannot be decrypted fails the sync before any Google request.
    sqlx::query(
        "INSERT INTO search_console_integrations(
           site_id,property_url,refresh_token_encrypted,connected_by
         ) VALUES($1,'sc-domain:example.com','not-a-token',$2)",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    let synced = h
        .router
        .clone()
        .oneshot(json_request(
            "POST",
            &format!(
                "/api/sites/{}/integrations/search-console/sync?from=2026-10-01&to=2026-10-08",
                h.site
            ),
            Some(&h.token),
            json!({}),
        ))
        .await
        .unwrap();
    assert!(!synced.status().is_success());
    let report = h
        .call(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08"}),
        )
        .await;
    assert_eq!(report["status"], "error", "{report}");
    assert!(report["lastError"].is_string(), "{report}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn bing_cached_range_follows_the_report_kind() {
    let h = harness_with(
        |pool| {
            plain_state(pool).with_bing(BingConfig {
                api_base: "https://bing.invalid".into(),
                encryption_key: [2_u8; 32],
                oauth: None,
            })
        },
        "UTC",
    )
    .await;
    sqlx::query(
        "INSERT INTO bing_webmaster_integrations(
           site_id,site_url,api_key_encrypted,connected_by,last_synced_at
         ) VALUES($1,'https://example.com/','x',$2,now())",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions)
         VALUES($1,'2026-10-05','total','',2,10),($1,'2026-09-28','query','budget',1,5)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let range = |dimension| json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08","dimension":dimension});
    let totals = h.call("bing_webmaster_report", range("date")).await;
    assert_eq!(totals["status"], "ok", "{totals}");
    assert_eq!(totals["cachedRange"]["through"], "2026-10-05", "{totals}");
    let queries = h.call("bing_webmaster_report", range("query")).await;
    assert_eq!(queries["rows"], json!([]), "{queries}");
    assert_eq!(queries["cachedRange"]["from"], "2026-09-28", "{queries}");
    assert_eq!(queries["cachedRange"]["through"], "2026-09-28");
    assert!(queries["statusMessage"]
        .as_str()
        .unwrap()
        .contains("2026-09-28"));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn a_failed_manual_bing_sync_is_reported_and_empty_kinds_are_named() {
    let h = harness_with(
        |pool| {
            plain_state(pool).with_bing(BingConfig {
                api_base: "https://bing.invalid".into(),
                encryption_key: [2_u8; 32],
                oauth: None,
            })
        },
        "UTC",
    )
    .await;
    sqlx::query(
        "INSERT INTO bing_webmaster_integrations(
           site_id,site_url,api_key_encrypted,connected_by,last_synced_at
         ) VALUES($1,'https://example.com/','not-a-key',$2,now())",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions)
         VALUES($1,'2026-10-05','total','',2,10)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let range = |dimension| json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08","dimension":dimension});
    // Daily totals exist but no query rows: the message names the missing kind.
    let queries = h.call("bing_webmaster_report", range("query")).await;
    assert_eq!(queries["status"], "ok", "{queries}");
    assert!(queries["cachedRange"].is_null(), "{queries}");
    assert!(queries["statusMessage"]
        .as_str()
        .unwrap()
        .contains("no query rows"));

    let synced = h
        .router
        .clone()
        .oneshot(json_request(
            "POST",
            &format!("/api/sites/{}/integrations/bing/sync", h.site),
            Some(&h.token),
            json!({}),
        ))
        .await
        .unwrap();
    assert!(!synced.status().is_success());
    let totals = h.call("bing_webmaster_report", range("date")).await;
    assert_eq!(totals["status"], "error", "{totals}");
    assert!(totals["lastError"].is_string());
    // Rows from the earlier sync are still served.
    assert_eq!(totals["rows"].as_array().unwrap().len(), 1, "{totals}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn cached_rows_without_a_usable_connection_are_explained() {
    let h = harness_with(
        |pool| {
            plain_state(pool)
                .with_search_console(google_config())
                .with_bing(BingConfig {
                    api_base: "https://bing.invalid".into(),
                    encryption_key: [2_u8; 32],
                    oauth: None,
                })
        },
        "UTC",
    )
    .await;
    // Google metrics outlive a deleted connection.
    sqlx::query(
        "INSERT INTO search_console_metrics(
           site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
         ) VALUES($1,'2026-10-02','budget app','https://example.com/','usa','DESKTOP',3,40,0.075,6)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let range = json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08"});
    let google = h.call("search_console_report", range.clone()).await;
    assert_eq!(google["status"], "not_connected", "{google}");
    assert_eq!(google["cachedRange"]["from"], "2026-10-02", "{google}");
    assert!(google["statusMessage"]
        .as_str()
        .unwrap()
        .contains("no longer connected"));

    // An OAuth Bing connection cannot sync once the deployment drops its OAuth client.
    sqlx::query(
        "INSERT INTO bing_webmaster_integrations(
           site_id,site_url,api_key_encrypted,connected_by,last_synced_at,auth_kind
         ) VALUES($1,'https://example.com/','x',$2,now(),'oauth')",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    let bing = h.call("bing_webmaster_report", range).await;
    assert_eq!(bing["status"], "not_configured", "{bing}");
    assert!(bing["statusMessage"].as_str().unwrap().contains("API key"));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn dimension_report_views_reconcile_with_the_summary() {
    let h = harness_with(plain_state, "America/Denver").await;
    let pv = |at, visitor, path, referrer| Ev {
        at,
        visitor,
        path,
        referrer_host: referrer,
        ..Default::default()
    };
    h.insert(&[
        pv("2026-10-06T15:00:00Z", "a", "/", Some("www.google.com")),
        pv("2026-10-06T15:01:00Z", "a", "/pricing/", None),
        pv("2026-10-07T16:00:00Z", "b", "/", None),
        // Custom events are not page views, even on a page with views.
        Ev {
            name: Some("signup_cta_click"),
            ..pv("2026-10-07T16:00:05Z", "b", "/", None)
        },
        Ev {
            name: Some("landing_view"),
            ..pv("2026-10-07T16:00:06Z", "b", "/", Some("www.google.com"))
        },
        // A visitor who only sent a custom event, from a page with no page views.
        Ev {
            name: Some("newsletter_signup"),
            ..pv(
                "2026-10-07T17:00:00Z",
                "e",
                "/newsletter/",
                Some("news.example"),
            )
        },
        // A visitor who only sent a custom event from a page others viewed.
        Ev {
            name: Some("scroll_depth"),
            ..pv("2026-10-07T17:30:00Z", "f", "/", None)
        },
        // Bots never count.
        Ev {
            class: Some("bot"),
            ..pv("2026-10-07T16:00:00Z", "z", "/", None)
        },
        // 2026-10-09 05:30 UTC is still 2026-10-08 in Denver: inside the range.
        pv("2026-10-09T05:30:00Z", "c", "/blog/", None),
        // 2026-10-09 07:00 UTC is 2026-10-09 in Denver: outside it.
        pv("2026-10-09T07:00:00Z", "d", "/blog/", None),
    ])
    .await;
    let range = json!({"siteId":h.site,"from":"2026-10-06","to":"2026-10-08"});
    let summary = h.call("analytics_summary", range.clone()).await;
    assert_eq!(summary["metrics"]["pageViews"]["current"], 4, "{summary}");
    assert_eq!(summary["metrics"]["customEvents"]["current"], 4);
    for dimension in ["page", "referrer", "source", "country", "device"] {
        let mut arguments = range.clone();
        arguments["dimension"] = json!(dimension);
        let report = h.call("dimension_report", arguments).await;
        let total: i64 = rows_by_value(&report)
            .values()
            .map(|(views, _)| views)
            .sum();
        assert_eq!(
            total, 4,
            "{dimension} views must sum to pageViews: {report}"
        );
        let latest: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT max(received_at) FROM events WHERE site_id=$1")
                .bind(h.site)
                .fetch_one(&h.pool)
                .await
                .unwrap();
        let reported: chrono::DateTime<chrono::Utc> =
            serde_json::from_value(report["dataThrough"].clone()).unwrap();
        assert_eq!(reported, latest, "{report}");
        assert_eq!(report["evidence"]["eventName"], "pageview", "{report}");
        assert_eq!(report["evidence"]["trafficClass"], "human");
    }
    let mut arguments = range.clone();
    arguments["dimension"] = json!("page");
    let pages = rows_by_value(&h.call("dimension_report", arguments).await);
    for row in summary["topPages"].as_array().unwrap() {
        let path = row["value"].as_str().unwrap();
        assert_eq!(
            pages[path],
            (
                row["views"].as_i64().unwrap(),
                row["visitors"].as_i64().unwrap()
            ),
            "{path}"
        );
    }
    assert_eq!(pages["/"], (2, 2));
    assert!(!pages.contains_key("/newsletter/"), "{pages:?}");
    assert_eq!(
        h.call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-06",
            "to":"2026-10-08","dimension":"page"})
        )
        .await["truncated"],
        false
    );
    let cut = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-06","to":"2026-10-08",
                   "dimension":"page","limit":1}),
        )
        .await;
    assert_eq!(cut["truncated"], true, "{cut}");
    assert_eq!(cut["rows"].as_array().unwrap().len(), 1);

    // The dashboard's dimension reports count the same page views.
    let rest = |dimension: &'static str| {
        let h = &h;
        async move {
            let response = h
                .router
                .clone()
                .oneshot(json_request(
                    "GET",
                    &format!(
                        "/api/sites/{}/reports/{dimension}?from=2026-10-06&to=2026-10-08",
                        h.site
                    ),
                    Some(&h.token),
                    json!({}),
                ))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            body_json(response.into_body()).await
        }
    };
    let rest_pages = rest("pages").await;
    let home = rest_pages
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["value"] == "/")
        .unwrap();
    assert_eq!(
        (home["views"].clone(), home["visitors"].clone()),
        (json!(2), json!(2))
    );
    for dimension in ["pages", "referrers", "sources", "countries"] {
        let rows = rest(dimension).await;
        let total: i64 = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["views"].as_i64().unwrap())
            .sum();
        assert_eq!(total, 4, "{dimension}: {rows}");
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn reports_state_when_tracking_began_and_why_comparisons_are_missing() {
    let h = harness_with(plain_state, "America/Denver").await;
    let site_listed = |sites: &Value| {
        sites["sites"]
            .as_array()
            .unwrap()
            .iter()
            .find(|site| site["id"] == json!(h.site))
            .cloned()
            .unwrap()
    };
    let empty = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08"}),
        )
        .await;
    assert!(empty["coverage"]["trackingStartedAt"].is_null(), "{empty}");
    assert!(empty["coverage"]["effectiveFrom"].is_null());
    assert!(empty["coverage"]["note"]
        .as_str()
        .unwrap()
        .contains("No events"));
    assert_eq!(empty["comparison"]["available"], false, "{empty}");
    assert!(empty["comparison"]["reason"]
        .as_str()
        .unwrap()
        .contains("retention"));
    assert!(empty["metrics"]["pageViews"]["change_percent"].is_null());
    assert!(site_listed(&h.call("list_sites", json!({})).await)["trackingStartedAt"].is_null());

    // 2026-10-06 03:00 UTC is still 2026-10-05 in Denver.
    h.insert(&[
        Ev {
            at: "2026-10-06T03:00:00Z",
            visitor: "a",
            path: "/",
            ..Default::default()
        },
        Ev {
            at: "2026-10-07T18:00:00Z",
            visitor: "b",
            path: "/",
            ..Default::default()
        },
    ])
    .await;
    // The earliest event counts whatever its traffic class.
    h.insert(&[Ev {
        at: "2026-10-06T02:00:00Z",
        visitor: "bot",
        path: "/",
        class: Some("bot"),
        ..Default::default()
    }])
    .await;
    let listed = site_listed(&h.call("list_sites", json!({})).await);
    assert_eq!(
        listed["trackingStartedAt"], "2026-10-06T02:00:00Z",
        "{listed}"
    );
    assert_eq!(listed["retentionDays"], 365);
    sqlx::query("DELETE FROM events WHERE site_id=$1 AND visitor_id='bot'")
        .bind(h.site)
        .execute(&h.pool)
        .await
        .unwrap();
    let listed = site_listed(&h.call("list_sites", json!({})).await);
    assert_eq!(
        listed["trackingStartedAt"], "2026-10-06T03:00:00Z",
        "{listed}"
    );

    // A token without analytics:read sees sites, not when their tracking began.
    let sites_only = h.token_with(json!(["sites:read"])).await;
    let response = h
        .router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/mcp",
            Some(&sites_only),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"list_sites","arguments":{}}}),
        ))
        .await
        .unwrap();
    let body = body_json(response.into_body()).await;
    let listed = site_listed(&body["result"]["structuredContent"]);
    assert!(listed["trackingStartedAt"].is_null(), "{listed}");

    // A range entirely before tracking began has no data at all.
    let before = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-09-01","to":"2026-09-30"}),
        )
        .await;
    assert!(before["coverage"]["effectiveFrom"].is_null(), "{before}");
    assert!(before["coverage"]["note"]
        .as_str()
        .unwrap()
        .contains("after this range"));

    let summary = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-09-01","to":"2026-10-08"}),
        )
        .await;
    let coverage = &summary["coverage"];
    assert_eq!(
        coverage["trackingStartedAt"], "2026-10-06T03:00:00Z",
        "{summary}"
    );
    assert_eq!(coverage["requestedFrom"], "2026-09-01");
    assert_eq!(coverage["effectiveFrom"], "2026-10-05");
    assert!(coverage["note"].as_str().unwrap().contains("2026-10-05"));
    let comparison = &summary["comparison"];
    assert_eq!(comparison["available"], false, "{summary}");
    assert_eq!(comparison["from"], "2026-07-25");
    assert_eq!(comparison["to"], "2026-08-31");
    assert!(comparison["reason"]
        .as_str()
        .unwrap()
        .contains("earliest retained event: 2026-10-05"));
    assert!(summary["metrics"]["pageViews"]["change_percent"].is_null());

    // Tracking began at 21:00 on 10-05, so 10-05 alone is a partial previous day.
    let late = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-06","to":"2026-10-06"}),
        )
        .await;
    assert_eq!(late["comparison"]["available"], true, "{late}");
    assert!(late["comparison"]["reason"]
        .as_str()
        .unwrap()
        .contains("partial"));

    // The previous period (10-05..10-06) holds the first tracked day: comparable (partially).
    let summary = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-08"}),
        )
        .await;
    assert_eq!(summary["comparison"]["available"], true, "{summary}");
    assert!(summary["coverage"]["note"].is_null(), "{summary}");
    // Comparable, but no custom events before: that one change is null.
    assert!(summary["metrics"]["customEvents"]["change_percent"].is_null());
    assert!(summary["definitions"]["change_percent"].is_string());
    assert_eq!(summary["coverage"]["effectiveFrom"], "2026-10-07");

    // The previous period (10-04..10-05) began before tracking: partial.
    let summary = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-06","to":"2026-10-07"}),
        )
        .await;
    assert_eq!(summary["comparison"]["available"], true, "{summary}");
    assert!(summary["comparison"]["reason"]
        .as_str()
        .unwrap()
        .contains("partial"));

    let report = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-09-01","to":"2026-10-08","dimension":"page"}),
        )
        .await;
    assert_eq!(
        report["coverage"]["effectiveFrom"], "2026-10-05",
        "{report}"
    );

    // A previous period with only bot traffic cannot be compared.
    h.insert(&[
        Ev {
            at: "2026-10-12T18:00:00Z",
            visitor: "c",
            path: "/",
            ..Default::default()
        },
        Ev {
            at: "2026-10-11T18:00:00Z",
            visitor: "crawler",
            path: "/",
            class: Some("bot"),
            ..Default::default()
        },
    ])
    .await;
    let summary = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-12","to":"2026-10-12"}),
        )
        .await;
    assert_eq!(summary["comparison"]["available"], false, "{summary}");
    assert!(summary["comparison"]["reason"]
        .as_str()
        .unwrap()
        .contains("no human traffic"));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn reports_take_filters_and_a_secondary_dimension() {
    let h = harness_with(
        |pool| plain_state(pool).with_search_console(google_config()),
        "UTC",
    )
    .await;
    let pv = |visitor, path, source: Option<&'static str>, country| Ev {
        at: "2026-10-07T12:00:00Z",
        visitor,
        path,
        utm_source: source,
        country: Some(country),
        ..Default::default()
    };
    h.insert(&[
        pv("a", "/blog/one/", Some("google"), "US"),
        pv("a", "/blog/two/", Some("google"), "US"),
        pv("b", "/blog/one/", Some("newsletter"), "DE"),
        pv("c", "/compare/ynab/", Some("google"), "US"),
        pv("d", "/", None, "SG"),
        // 100%_off must match literally, not as a pattern.
        pv("e", "/100%_off/", Some("Google"), "US"),
    ])
    .await;
    let range = |extra: Value| {
        let mut arguments = json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"});
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };

    let blog = h
        .call(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"page","op":"starts_with","value":"/blog/"}]})),
        )
        .await;
    assert_eq!(blog["metrics"]["pageViews"]["current"], 3, "{blog}");
    assert_eq!(blog["metrics"]["visitors"]["current"], 2);
    assert_eq!(blog["filters"][0]["op"], "starts_with");
    assert_eq!(blog["topPages"].as_array().unwrap().len(), 2);

    // Filters apply to the previous period too.
    h.insert(&[
        Ev {
            at: "2026-10-06T12:00:00Z",
            visitor: "p",
            path: "/blog/one/",
            ..Default::default()
        },
        Ev {
            at: "2026-10-06T12:00:00Z",
            visitor: "q",
            path: "/pricing/",
            ..Default::default()
        },
        Ev {
            at: "2026-10-06T12:05:00Z",
            visitor: "q",
            path: "/about/",
            ..Default::default()
        },
    ])
    .await;
    let blog = h
        .call(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"page","op":"starts_with","value":"/blog/"}]})),
        )
        .await;
    assert_eq!(blog["metrics"]["pageViews"]["previous"], 1, "{blog}");
    assert_eq!(blog["metrics"]["pageViews"]["change_percent"], 200.0);
    let none_before = h
        .call(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"page","op":"eq","value":"/compare/ynab/"}]})),
        )
        .await;
    assert_eq!(
        none_before["comparison"]["available"], false,
        "{none_before}"
    );
    assert!(none_before["comparison"]["reason"]
        .as_str()
        .unwrap()
        .contains("matches the filters"));

    // Several filters, scalar and list, with a secondary dimension and a limit.
    let combined = h
        .call(
            "dimension_report",
            range(
                json!({"dimension":"page","secondaryDimension":"country","limit":1,
                "filters":[
                    {"dimension":"source","op":"in","value":["google","newsletter"]},
                    {"dimension":"page","op":"starts_with","value":"/blog/"},
                    {"dimension":"country","op":"neq","value":"DE"}
                ]}),
            ),
        )
        .await;
    assert_eq!(
        combined["filters"].as_array().unwrap().len(),
        3,
        "{combined}"
    );
    assert_eq!(combined["truncated"], true, "{combined}");
    assert_eq!(combined["rows"][0]["value"], "/blog/one/");
    assert_eq!(combined["rows"][0]["secondary"], "US");
    assert_eq!(combined["rows"][0]["views"], 1);

    // Landing page by source: what did Google send to /compare/ynab/?
    let report = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page","secondaryDimension":"source",
                         "filters":[{"dimension":"source","op":"eq","value":"google"}]})),
        )
        .await;
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{report}");
    assert!(rows.iter().all(|row| row["secondary"] == "google"));
    assert_eq!(report["secondaryDimension"], "source");
    assert!(rows
        .iter()
        .any(|row| row["value"] == "/compare/ynab/" && row["views"] == 1));

    // contains ignores case; in takes a list; neq keeps rows whose value is missing.
    let total = |report: &Value| -> i64 {
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["views"].as_i64().unwrap())
            .sum()
    };
    let google = h
        .call(
            "dimension_report",
            range(json!({"dimension":"country",
                         "filters":[{"dimension":"source","op":"contains","value":"GOOG"}]})),
        )
        .await;
    assert_eq!(total(&google), 4, "{google}");
    let listed = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"country","op":"in","value":["DE","SG"]}]})),
        )
        .await;
    assert_eq!(total(&listed), 2, "{listed}");
    let not_google = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"source","op":"neq","value":"google"}]})),
        )
        .await;
    assert_eq!(total(&not_google), 3, "{not_google}");
    let literal = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"page","op":"starts_with","value":"/100%_"}]})),
        )
        .await;
    assert_eq!(total(&literal), 1, "{literal}");

    // The negated operators keep rows whose value is missing or different.
    let not_contains = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"source","op":"not_contains","value":"goog"}]})),
        )
        .await;
    assert_eq!(total(&not_contains), 2, "{not_contains}");
    let not_blog = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"page","op":"not_starts_with","value":"/blog/"}]})),
        )
        .await;
    assert_eq!(total(&not_blog), 3, "{not_blog}");
    let not_in = h
        .call(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"country","op":"not_in","value":["US"]}]})),
        )
        .await;
    assert_eq!(total(&not_in), 2, "{not_in}");
    // A session with a matching and an excluded page view: engagement uses the match only.
    let one_page = h
        .call(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"page","op":"eq","value":"/blog/two/"}]})),
        )
        .await;
    assert_eq!(one_page["metrics"]["sessions"]["current"], 1, "{one_page}");
    assert_eq!(one_page["metrics"]["bounceRate"], 100.0);

    for (arguments, message) in [
        (
            json!({"dimension":"page","filters":null}),
            "must be an array",
        ),
        (
            json!({"dimension":"page","secondaryDimension":null}),
            "invalid secondaryDimension",
        ),
        (
            json!({"dimension":"page","filters":[{"dimension":"page","op":"contains",
                   "value":"x","caseSensitive":true}]}),
            "unknown filter property",
        ),
        (
            json!({"dimension":"page","filters":[{"dimension":"page","op":"in",
                   "value":["ok","nul\u{0}"]}]}),
            "NUL",
        ),
        (
            json!({"dimension":"page","secondaryDimension":"page"}),
            "must differ",
        ),
        (
            json!({"dimension":"page","filters":[{"dimension":"nope","op":"eq","value":"x"}]}),
            "filter dimension",
        ),
        (
            json!({"dimension":"page","filters":[{"dimension":"page","op":"like","value":"x"}]}),
            "filter op",
        ),
        (
            json!({"dimension":"page","filters":[{"dimension":"page","op":"in","value":"x"}]}),
            "list",
        ),
    ] {
        let refused = h.call_raw("dimension_report", range(arguments)).await;
        let text = refused.to_string();
        assert!(text.contains(message), "{text}");
    }

    sqlx::query(
        "INSERT INTO search_console_metrics(
           site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
         ) VALUES
           ($1,'2026-10-07','ynab alternative','https://example.com/compare/ynab/','usa','DESKTOP',5,50,0.1,4),
           ($1,'2026-10-07','ynab alternative','https://example.com/blog/one/','usa','DESKTOP',1,30,0.03,9),
           ($1,'2026-10-07','envelope budget','https://example.com/','usa','MOBILE',9,20,0.45,1)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let search = h
        .call(
            "search_console_report",
            range(json!({"dimension":"query","secondaryDimension":"page",
                         "filters":[{"dimension":"query","op":"contains","value":"YNAB"}]})),
        )
        .await;
    let rows = search["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{search}");
    assert_eq!(rows[0]["secondary"], "https://example.com/compare/ynab/");
    assert_eq!(rows[0]["clicks"], 5.0);

    // Synced rows exist for the dates, but none match: say so, not "no cached rows".
    sqlx::query(
        "INSERT INTO search_console_integrations(
           site_id,property_url,refresh_token_encrypted,connected_by,last_synced_at
         ) VALUES($1,'sc-domain:example.com','x',$2,now())",
    )
    .bind(h.site)
    .bind(h.user)
    .execute(&h.pool)
    .await
    .unwrap();
    let unmatched = h
        .call(
            "search_console_report",
            range(json!({"filters":[{"dimension":"query","op":"eq","value":"nothing like it"}]})),
        )
        .await;
    assert_eq!(unmatched["rows"], json!([]));
    assert!(
        unmatched["statusMessage"]
            .as_str()
            .unwrap()
            .contains("match the filters"),
        "{unmatched}"
    );

    // Refused filters are audited by argument name, never by value.
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agent_audit_log
         WHERE user_id=$1 AND action='dimension_report' AND outcome='error'
           AND input ? 'filters' AND input->'filters' = 'null'::jsonb",
    )
    .bind(h.user)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert!(audited > 0);

    // The schema ties the value's type to the operator.
    let listed = h
        .router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/mcp",
            Some(&h.token),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        ))
        .await
        .unwrap();
    let listed = body_json(listed.into_body()).await;
    let report = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "dimension_report")
        .unwrap();
    let variants = report["inputSchema"]["properties"]["filters"]["items"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(variants[0]["properties"]["value"]["type"], "string");
    assert!(!variants[0]["properties"]["op"]["enum"]
        .as_array()
        .unwrap()
        .contains(&json!("in")));
    assert_eq!(variants[1]["properties"]["value"]["type"], "array");
    assert_eq!(
        variants[1]["properties"]["op"]["enum"],
        json!(["in", "not_in"])
    );

    let backwards = h
        .call_raw(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-10-08","to":"2026-10-01"}),
        )
        .await;
    assert!(
        backwards.to_string().contains("invalid date range"),
        "{backwards}"
    );

    // Value length counts characters, not bytes.
    let accented = "é".repeat(256);
    h.call(
        "dimension_report",
        range(json!({"dimension":"page",
                     "filters":[{"dimension":"page","op":"eq","value":accented}]})),
    )
    .await;
    let too_long = h
        .call_raw(
            "dimension_report",
            range(json!({"dimension":"page",
                         "filters":[{"dimension":"page","op":"eq","value":"é".repeat(257)}]})),
        )
        .await;
    assert!(too_long.to_string().contains("too long"), "{too_long}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn dimension_report_returns_a_time_series_in_the_site_timezone() {
    let h = harness_with(plain_state, "America/Denver").await;
    let pv = |at, visitor, session| Ev {
        at,
        visitor,
        session: Some(session),
        path: "/",
        ..Default::default()
    };
    h.insert(&[
        // 2026-10-06 03:00 UTC is 2026-10-05 21:00 in Denver.
        pv("2026-10-06T03:00:00Z", "a", "a1"),
        pv("2026-10-06T03:10:00Z", "a", "a1"),
        pv("2026-10-07T18:00:00Z", "b", "b1"),
        pv("2026-10-08T18:00:00Z", "b", "b2"),
    ])
    .await;
    let report = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08","dimension":"date"}),
        )
        .await;
    let days: Vec<(String, i64, i64, i64)> = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["views"].as_i64().unwrap(),
                row["visitors"].as_i64().unwrap(),
                row["sessions"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        days,
        vec![
            ("2026-10-04".into(), 0, 0, 0),
            ("2026-10-05".into(), 2, 1, 1),
            ("2026-10-06".into(), 0, 0, 0),
            ("2026-10-07".into(), 1, 1, 1),
            ("2026-10-08".into(), 1, 1, 1),
        ],
        "{report}"
    );
    assert_eq!(report["truncated"], false);

    // A day with only a custom event still has its visitor, as a one-day summary does.
    h.insert(&[Ev {
        at: "2026-10-07T18:00:00Z",
        visitor: "e",
        session: Some("e1"),
        name: Some("signup"),
        path: "/",
        ..Default::default()
    }])
    .await;
    let series = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07","dimension":"date"}),
        )
        .await;
    let day = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"}),
        )
        .await;
    assert_eq!(
        series["rows"][0]["views"],
        day["metrics"]["pageViews"]["current"]
    );
    assert_eq!(
        series["rows"][0]["visitors"],
        day["metrics"]["visitors"]["current"]
    );
    assert_eq!(
        series["rows"][0]["sessions"],
        day["metrics"]["sessions"]["current"]
    );
    assert_eq!(series["rows"][0]["visitors"], 2, "{series}");

    // Without a limit, a whole hourly series comes back (more than 500 rows).
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,url,path)
         SELECT $1,t,'h','h'||t,'https://example.com/','/'
         FROM generate_series('2026-08-01T06:00:00Z'::timestamptz,
                              '2026-08-26T05:00:00Z'::timestamptz,'1 hour') t",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let hourly = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-08-01","to":"2026-08-25","dimension":"hour"}),
        )
        .await;
    assert_eq!(
        hourly["rows"].as_array().unwrap().len(),
        600,
        "{}",
        hourly["truncated"]
    );
    assert_eq!(hourly["truncated"], false);

    let hours = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-05","to":"2026-10-05","dimension":"hour"}),
        )
        .await;
    assert_eq!(
        hours["rows"][0]["value"], "2026-10-05 21:00-06:00",
        "{hours}"
    );

    // Sparse days with a limit: the series is filled first, then cut.
    let limited = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-01","to":"2026-10-08",
                   "dimension":"date","limit":3}),
        )
        .await;
    let values: Vec<&str> = limited["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap())
        .collect();
    assert_eq!(values, vec!["2026-10-01", "2026-10-02", "2026-10-03"]);
    assert_eq!(limited["truncated"], true);

    // As a secondary dimension, dates are only those with page views.
    let by_page = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08",
                   "dimension":"page","secondaryDimension":"date"}),
        )
        .await;
    assert_eq!(by_page["rows"].as_array().unwrap().len(), 3, "{by_page}");

    // Clocks fall back in Denver on 2026-11-01: 01:00 happens twice.
    h.insert(&[
        pv("2026-11-01T07:30:00Z", "c", "c1"),
        pv("2026-11-01T08:30:00Z", "c", "c2"),
    ])
    .await;
    let fall_back = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-11-01","to":"2026-11-01","dimension":"hour"}),
        )
        .await;
    let values: Vec<&str> = fall_back["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap())
        .collect();
    assert_eq!(
        values,
        vec!["2026-11-01 01:00-06:00", "2026-11-01 01:00-07:00"],
        "{fall_back}"
    );

    // Tool schemas allow a whole hourly series.
    let listed = h
        .router
        .clone()
        .oneshot(json_request(
            "POST",
            "/api/mcp",
            Some(&h.token),
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        ))
        .await
        .unwrap();
    let listed = body_json(listed.into_body()).await;
    for tool in listed["result"]["tools"].as_array().unwrap() {
        if matches!(
            tool["name"].as_str(),
            Some("dimension_report" | "search_console_report")
        ) {
            let limit = &tool["inputSchema"]["properties"]["limit"];
            assert_eq!(limit["maximum"], 9175, "{tool}");
            assert!(limit.get("default").is_none(), "{tool}");
        }
    }
    let weeks = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08","dimension":"week"}),
        )
        .await;
    let weeks: Vec<&str> = weeks["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap())
        .collect();
    assert_eq!(weeks, vec!["2026-10-05"]);

    // A filter on a time dimension works like any other.
    let one_day = h
        .call(
            "analytics_summary",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08",
                   "filters":[{"dimension":"date","op":"eq","value":"2026-10-07"}]}),
        )
        .await;
    assert_eq!(one_day["metrics"]["pageViews"]["current"], 1, "{one_day}");

    sqlx::query(
        "INSERT INTO search_console_metrics(
           site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
         ) VALUES($1,'2026-10-05','a','p','usa','DESKTOP',1,10,0.1,3),
                 ($1,'2026-10-06','b','p','usa','DESKTOP',9,10,0.9,1)",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let search = h
        .call(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08","dimension":"date"}),
        )
        .await;
    assert_eq!(search["rows"][0]["value"], "2026-10-05", "{search}");
    assert_eq!(search["rows"][1]["value"], "2026-10-06");
    assert_eq!(search["truncated"], false);
    // More than 100 days of Search Console dates come back without a limit.
    sqlx::query(
        "INSERT INTO search_console_metrics(
           site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
         ) SELECT $1,d::date,'q','p','usa','DESKTOP',1,10,0.1,3
           FROM generate_series('2026-01-01'::date,'2026-05-31'::date,'1 day') d",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let long = h
        .call(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-01-01","to":"2026-05-31","dimension":"date"}),
        )
        .await;
    assert_eq!(long["rows"].as_array().unwrap().len(), 151);
    assert_eq!(long["truncated"], false);
    let cut = h
        .call(
            "search_console_report",
            json!({"siteId":h.site,"from":"2026-10-04","to":"2026-10-08",
                   "dimension":"date","limit":1}),
        )
        .await;
    assert_eq!(cut["truncated"], true, "{cut}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn time_buckets_follow_summer_time_for_zone_names_postgres_reads_as_abbreviations() {
    let h = harness_with(plain_state, "CET").await;
    // 22:30 UTC on 1 July is 00:30 on 2 July in CET summer time (UTC+2).
    h.insert(&[Ev {
        at: "2026-07-01T22:30:00Z",
        visitor: "a",
        path: "/",
        ..Default::default()
    }])
    .await;
    let report = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":"2026-07-02","to":"2026-07-02","dimension":"date"}),
        )
        .await;
    assert_eq!(report["rows"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["rows"][0]["value"], "2026-07-02");
    assert_eq!(report["rows"][0]["views"], 1);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn entry_and_exit_pages_describe_sessions() {
    let h = harness_with(plain_state, "UTC").await;
    let pv = |at, session, path, source: Option<&'static str>| Ev {
        at,
        visitor: session,
        session: Some(session),
        path,
        utm_source: source,
        ..Default::default()
    };
    h.insert(&[
        pv("2026-10-07T10:00:00Z", "s1", "/", Some("google")),
        pv("2026-10-07T10:01:00Z", "s1", "/pricing/", None),
        pv("2026-10-07T11:00:00Z", "s2", "/blog/", Some("google")),
        pv("2026-10-07T12:00:00Z", "s3", "/blog/", Some("newsletter")),
        pv("2026-10-07T12:02:00Z", "s3", "/signup/", None),
        Ev {
            name: Some("signup"),
            ..pv("2026-10-07T12:03:00Z", "s3", "/signup/", None)
        },
        // A session from before the range does not set the entry page.
        pv("2026-10-06T23:59:00Z", "s4", "/old/", None),
        pv("2026-10-07T00:00:30Z", "s4", "/pricing/", None),
    ])
    .await;
    let range = |extra: Value| {
        let mut arguments = json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"});
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };
    let rows = |report: &Value| -> std::collections::BTreeMap<String, Value> {
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["value"].as_str().unwrap().to_owned(), row.clone()))
            .collect()
    };
    let entries = h
        .call("dimension_report", range(json!({"dimension":"entry_page"})))
        .await;
    let entry = rows(&entries);
    assert_eq!(entry["/blog/"]["views"], 3, "{entries}");
    assert_eq!(entry["/blog/"]["sessions"], 2);
    assert_eq!(entry["/blog/"]["bounceRate"], 50.0);
    assert_eq!(entry["/"]["views"], 2);
    assert_eq!(entry["/"]["bounceRate"], 0.0);
    assert_eq!(entry["/pricing/"]["sessions"], 1);
    assert!(!entry.contains_key("/old/"));

    let exits = rows(
        &h.call("dimension_report", range(json!({"dimension":"exit_page"})))
            .await,
    );
    assert_eq!(exits["/signup/"]["sessions"], 1);
    assert_eq!(exits["/blog/"]["sessions"], 1);
    assert_eq!(exits["/pricing/"]["sessions"], 2);

    // Entry page by source, and sessions that landed on /blog/.
    let by_source = h
        .call(
            "dimension_report",
            range(
                json!({"dimension":"entry_page","secondaryDimension":"entry_source",
                         "filters":[{"dimension":"entry_page","op":"eq","value":"/blog/"}]}),
            ),
        )
        .await;
    let pairs: Vec<(String, String, i64)> = by_source["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["secondary"].as_str().unwrap().to_owned(),
                row["views"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        // The newsletter session's later /signup/ view stays with its landing source.
        vec![
            ("/blog/".into(), "newsletter".into(), 2),
            ("/blog/".into(), "google".into(), 1)
        ],
        "{by_source}"
    );
    let landed = h
        .call(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"entry_page","op":"eq","value":"/blog/"}]})),
        )
        .await;
    assert_eq!(landed["metrics"]["pageViews"]["current"], 3, "{landed}");
    assert_eq!(landed["metrics"]["sessions"]["current"], 2);
    assert_eq!(landed["metrics"]["customEvents"]["current"], 1);

    // Bounce counts whole sessions under a session filter, in both tools.
    let both = json!([{"dimension":"entry_page","op":"eq","value":"/blog/"},
                      {"dimension":"page","op":"eq","value":"/blog/"}]);
    let summary = h
        .call("analytics_summary", range(json!({"filters":both})))
        .await;
    assert_eq!(summary["metrics"]["bounceRate"], 50.0, "{summary}");
    let report = h
        .call(
            "dimension_report",
            range(json!({"dimension":"entry_page","filters":both})),
        )
        .await;
    assert_eq!(report["rows"][0]["bounceRate"], 50.0, "{report}");
    // A session that matches only through a custom event is not in the engagement figures:
    // s5 lands on /blog/ and its only /promo/ event is a custom one.
    h.insert(&[
        pv("2026-10-07T13:00:00Z", "s5", "/blog/", None),
        Ev {
            name: Some("promo_click"),
            ..pv("2026-10-07T13:01:00Z", "s5", "/promo/", None)
        },
    ])
    .await;
    let with_signup = json!([{"dimension":"entry_page","op":"eq","value":"/blog/"},
                             {"dimension":"page","op":"in","value":["/promo/","/signup/"]}]);
    let summary = h
        .call("analytics_summary", range(json!({"filters":with_signup})))
        .await;
    let report = h
        .call(
            "dimension_report",
            range(json!({"dimension":"entry_page","filters":with_signup})),
        )
        .await;
    assert_eq!(summary["metrics"]["bounceRate"], 0.0, "{summary}");
    assert_eq!(report["rows"][0]["bounceRate"], 0.0, "{report}");
    let daily = h
        .call(
            "dimension_report",
            range(json!({"dimension":"date","filters":with_signup})),
        )
        .await;
    assert_eq!(daily["rows"][0]["bounceRate"], 0.0, "{daily}");

    // Plain reports carry no bounce rate.
    let pages = h
        .call("dimension_report", range(json!({"dimension":"page"})))
        .await;
    assert!(pages["rows"][0].get("bounceRate").is_none(), "{pages}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn self_referrals_are_grouped_as_internal() {
    let h = harness_with(plain_state, "UTC").await;
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1")
        .bind(h.site)
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let own: &'static str = Box::leak(domain.clone().into_boxed_str());
    let www: &'static str = Box::leak(format!("www.{domain}").into_boxed_str());
    let app: &'static str = Box::leak(format!("app.{domain}").into_boxed_str());
    let lookalike: &'static str = Box::leak(format!("not{domain}").into_boxed_str());
    let pv = |visitor, referrer| Ev {
        at: "2026-10-07T12:00:00Z",
        visitor,
        path: "/",
        referrer_host: referrer,
        ..Default::default()
    };
    h.insert(&[
        pv("a", Some("www.google.com")),
        pv("a", Some(own)),
        pv("a", Some(www)),
        pv("b", Some(app)),
        pv("c", Some("checkout.stripe.com")),
        pv("d", Some(lookalike)),
        pv("e", None),
    ])
    .await;
    let range =
        json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07","dimension":"referrer"});
    let referrers = |report: Value| -> std::collections::BTreeMap<String, i64> {
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["value"].as_str().unwrap().to_owned(),
                    row["views"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    let rows = referrers(h.call("dimension_report", range.clone()).await);
    assert_eq!(rows["(internal)"], 3, "{rows:?}");
    assert_eq!(rows["checkout.stripe.com"], 1);
    assert_eq!(rows[lookalike], 1, "a look-alike domain is not internal");
    assert_eq!(rows["(direct)"], 1);
    assert_eq!(rows.values().sum::<i64>(), 7);

    // Mark the payment provider's return page as internal.
    let set = |domains: Value| {
        let h = &h;
        async move {
            h.router
                .clone()
                .oneshot(json_request(
                    "PUT",
                    &format!("/api/sites/{}/internal-domains", h.site),
                    Some(&h.token),
                    json!({"domains":domains}),
                ))
                .await
                .unwrap()
        }
    };
    for bad in [
        "https://checkout.stripe.com/pay",
        "user@checkout.stripe.com",
        "checkout.stripe.com?x=1",
        "checkout.stripe.com#top",
        "checkout.stripe.com:443",
        "-checkout.stripe.com",
        "checkout-.stripe.com",
        "checkout.stripe.com\\",
    ] {
        let refused = set(json!([bad])).await;
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{bad}");
    }
    let saved = set(json!(["Checkout.Stripe.com", "checkout.stripe.com"])).await;
    assert_eq!(saved.status(), StatusCode::OK);
    let site = body_json(saved.into_body()).await;
    assert_eq!(site["internalDomains"], json!(["checkout.stripe.com"]));
    let rows = referrers(h.call("dimension_report", range.clone()).await);
    assert_eq!(rows["(internal)"], 4, "{rows:?}");

    let mut by_source = range.clone();
    by_source["dimension"] = json!("source");
    let rows = referrers(h.call("dimension_report", by_source).await);
    assert_eq!(rows["(internal)"], 4, "{rows:?}");

    // A UTM source wins over an internal referrer; a trailing-dot host is still internal;
    // the landing source of an internal-only session is (internal).
    let dotted: &'static str = Box::leak(format!("{domain}.").into_boxed_str());
    h.insert(&[
        Ev {
            utm_source: Some("newsletter"),
            ..pv("f", Some(own))
        },
        pv("g", Some(dotted)),
    ])
    .await;
    let mut by_source = range.clone();
    by_source["dimension"] = json!("source");
    let rows = referrers(h.call("dimension_report", by_source).await);
    assert_eq!(rows["newsletter"], 1, "{rows:?}");
    assert_eq!(rows["(internal)"], 5, "{rows:?}");
    let mut landings = range.clone();
    landings["dimension"] = json!("entry_source");
    landings["filters"] = json!([{"dimension":"referrer","op":"eq","value":"(internal)"}]);
    let rows = referrers(h.call("dimension_report", landings).await);
    // b, c and g land from internal referrers; f's landing source is its UTM source.
    assert!(rows["(internal)"] >= 3, "{rows:?}");
    assert_eq!(rows["newsletter"], 1, "{rows:?}");

    // Clearing the list keeps only the site's own hosts internal.
    assert_eq!(set(json!([])).await.status(), StatusCode::OK);
    let rows = referrers(h.call("dimension_report", range.clone()).await);
    assert_eq!(rows["checkout.stripe.com"], 1, "{rows:?}");

    // A site configured as www.<domain> still treats the apex as internal.
    sqlx::query("UPDATE sites SET domain='www.'||domain WHERE id=$1")
        .bind(h.site)
        .execute(&h.pool)
        .await
        .unwrap();
    let rows = referrers(h.call("dimension_report", range.clone()).await);
    assert_eq!(rows["(internal)"], 5, "{rows:?}");
    sqlx::query("UPDATE sites SET domain=substr(domain,5) WHERE id=$1")
        .bind(h.site)
        .execute(&h.pool)
        .await
        .unwrap();
    assert_eq!(
        set(json!(["checkout.stripe.com"])).await.status(),
        StatusCode::OK
    );

    // The dashboard's referrer report groups them the same way.
    let response = h
        .router
        .clone()
        .oneshot(json_request(
            "GET",
            &format!(
                "/api/sites/{}/reports/referrers?from=2026-10-07&to=2026-10-07",
                h.site
            ),
            Some(&h.token),
            json!({}),
        ))
        .await
        .unwrap();
    let rest = body_json(response.into_body()).await;
    let internal = rest
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["value"] == "(internal)")
        .unwrap();
    assert_eq!(internal["views"], 6, "{rest}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn channels_group_sources() {
    let h = harness_with(plain_state, "UTC").await;
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1")
        .bind(h.site)
        .fetch_one(&h.pool)
        .await
        .unwrap();
    let own: &'static str = Box::leak(domain.into_boxed_str());
    // Each visitor views its own page, so each event's channel can be checked.
    let ev = |visitor: &'static str, referrer: Option<&'static str>, source, medium| Ev {
        at: "2026-10-07T12:00:00Z",
        visitor,
        path: Box::leak(format!("/{visitor}/").into_boxed_str()),
        referrer_host: referrer,
        utm_source: source,
        utm_medium: medium,
        ..Default::default()
    };
    let cases = [
        (
            ev("a", Some("www.google.com"), None, None),
            "Organic Search",
        ),
        (ev("b", Some("bing.com"), None, None), "Organic Search"),
        (ev("c", None, Some("google"), None), "Organic Search"),
        (
            ev("d", Some("gemini.google.com"), None, None),
            "AI Assistants",
        ),
        (ev("e", Some("chatgpt.com"), None, None), "AI Assistants"),
        (ev("f", None, Some("google"), Some("cpc")), "Paid Search"),
        (ev("g", None, Some("facebook"), Some("paid")), "Paid Social"),
        (
            ev("h", Some("m.facebook.com"), None, None),
            "Organic Social",
        ),
        (ev("i", None, Some("weekly"), Some("email")), "Email"),
        (ev("j", Some("mail.google.com"), None, None), "Email"),
        (ev("k", None, None, None), "Direct"),
        (ev("l", Some(own), None, None), "Internal"),
        (ev("m", Some("example.org"), None, None), "Referral"),
        (ev("n", None, Some("partner"), None), "Other Campaign"),
        // Look-alike and non-search Google hosts are referrals.
        (ev("o", Some("google.example.com"), None, None), "Referral"),
        (ev("p", Some("docs.google.com"), None, None), "Referral"),
        // A campaign tag alone is a campaign, not direct or internal.
        (
            Ev {
                utm_campaign: Some("launch"),
                ..ev("q", None, None, None)
            },
            "Other Campaign",
        ),
        (
            Ev {
                utm_campaign: Some("launch"),
                ..ev("r", Some(own), None, None)
            },
            "Other Campaign",
        ),
        // A domain-form UTM source is recognised; the campaign source beats the referrer.
        (
            ev("s", None, Some("google.com"), Some("cpc")),
            "Paid Search",
        ),
        (
            ev("t", Some("www.google.com"), Some("facebook"), Some("paid")),
            "Paid Social",
        ),
        // Email sources match whole names only.
        (
            ev("u", None, Some("mailchimp-alternative"), None),
            "Other Campaign",
        ),
        (ev("v", None, Some("partner"), Some("cpc")), "Paid Other"),
        (
            ev("w", None, Some("gemini.google.com"), None),
            "AI Assistants",
        ),
        (
            ev("x", None, Some("google.co.uk"), Some("cpc")),
            "Paid Search",
        ),
        (
            ev("y", Some("pinterest.example.com"), None, None),
            "Referral",
        ),
    ];
    h.insert(
        &cases
            .iter()
            .map(|(event, _)| event.clone())
            .collect::<Vec<_>>(),
    )
    .await;
    let range = json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"});
    let mut by_page = range.clone();
    by_page["dimension"] = json!("page");
    by_page["secondaryDimension"] = json!("channel");
    let report = h.call("dimension_report", by_page).await;
    let assigned: std::collections::BTreeMap<String, String> = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["secondary"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    for (event, channel) in &cases {
        assert_eq!(assigned[event.path], *channel, "{}", event.path);
    }
    let mut arguments = range.clone();
    arguments["dimension"] = json!("channel");
    let report = h.call("dimension_report", arguments).await;
    let counts: std::collections::BTreeMap<String, i64> = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["views"].as_i64().unwrap(),
            )
        })
        .collect();
    let mut expected = std::collections::BTreeMap::<String, i64>::new();
    for (_, channel) in &cases {
        *expected.entry((*channel).to_owned()).or_default() += 1;
    }
    assert_eq!(counts, expected);

    // www.google.com and utm_source=google are both Google.
    let mut arguments = range.clone();
    arguments["dimension"] = json!("source_name");
    let report = h.call("dimension_report", arguments).await;
    let google = report["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["value"] == "Google")
        .unwrap();
    assert_eq!(google["views"], 5, "{report}");

    // The landing channel of a session.
    h.insert(&[
        Ev {
            at: "2026-10-07T13:00:00Z",
            visitor: "z",
            path: "/",
            referrer_host: Some("chatgpt.com"),
            ..Default::default()
        },
        Ev {
            at: "2026-10-07T13:01:00Z",
            visitor: "z",
            path: "/pricing/",
            referrer_host: Some(own),
            ..Default::default()
        },
    ])
    .await;
    let mut arguments = range.clone();
    arguments["dimension"] = json!("entry_channel");
    arguments["filters"] = json!([{"dimension":"page","op":"eq","value":"/pricing/"}]);
    let report = h.call("dimension_report", arguments).await;
    assert_eq!(report["rows"][0]["value"], "AI Assistants", "{report}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn events_break_down_by_name_and_property_and_conversions_by_channel() {
    let h = harness_with(plain_state, "UTC").await;
    let ev = |at, visitor, path, name: Option<&'static str>, properties: Option<Value>| Ev {
        at,
        visitor,
        path,
        name,
        properties,
        ..Default::default()
    };
    h.insert(&[
        // a lands from Google on /compare/ynab/ and clicks the signup CTA there.
        Ev {
            referrer_host: Some("www.google.com"),
            ..ev("2026-10-07T10:00:00Z", "a", "/compare/ynab/", None, None)
        },
        ev(
            "2026-10-07T10:01:00Z",
            "a",
            "/compare/ynab/",
            Some("signup_cta_click"),
            Some(json!({"cluster":"compare","target":"signup"})),
        ),
        ev(
            "2026-10-07T10:02:00Z",
            "a",
            "/signup/",
            Some("signup"),
            None,
        ),
        // b arrives from ChatGPT and clicks a template.
        Ev {
            referrer_host: Some("chatgpt.com"),
            ..ev("2026-10-07T11:00:00Z", "b", "/templates/", None, None)
        },
        ev(
            "2026-10-07T11:01:00Z",
            "b",
            "/templates/",
            Some("signup_cta_click"),
            Some(json!({"cluster":"templates"})),
        ),
        ev(
            "2026-10-07T11:02:00Z",
            "b",
            "/templates/",
            Some("template_open"),
            None,
        ),
    ])
    .await;
    let range = |extra: Value| {
        let mut arguments = json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"});
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };
    let by_name = h
        .call("dimension_report", range(json!({"dimension":"event_name"})))
        .await;
    let names: Vec<(String, i64, i64)> = by_name["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["events"].as_i64().unwrap(),
                row["visitors"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        vec![
            ("signup_cta_click".into(), 2, 2),
            ("signup".into(), 1, 1),
            ("template_open".into(), 1, 1)
        ],
        "{by_name}"
    );
    assert!(by_name["rows"][0].get("views").is_none());

    let by_cluster = h
        .call(
            "dimension_report",
            range(json!({"dimension":"event_property","propertyKey":"cluster",
                         "secondaryDimension":"page",
                         "filters":[{"dimension":"event_name","op":"eq","value":"signup_cta_click"}]})),
        )
        .await;
    let clusters: Vec<(String, String)> = by_cluster["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["secondary"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        clusters,
        vec![
            ("compare".into(), "/compare/ynab/".into()),
            ("templates".into(), "/templates/".into())
        ],
        "{by_cluster}"
    );
    let missing_key = h
        .call_raw(
            "dimension_report",
            range(json!({"dimension":"event_property"})),
        )
        .await;
    assert!(
        missing_key.to_string().contains("propertyKey"),
        "{missing_key}"
    );

    // Custom events by the channel visitors arrived through.
    let by_channel = h
        .call(
            "dimension_report",
            range(json!({"dimension":"event_name","secondaryDimension":"entry_channel",
                         "filters":[{"dimension":"event_name","op":"eq","value":"signup_cta_click"}]})),
        )
        .await;
    let channels: Vec<&str> = by_channel["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["secondary"].as_str().unwrap())
        .collect();
    assert_eq!(
        channels,
        vec!["AI Assistants", "Organic Search"],
        "{by_channel}"
    );

    // Event rows under a session dimension carry the sessions' bounce rate (a and b each
    // viewed one page).
    let bounce = h
        .call(
            "dimension_report",
            range(json!({"dimension":"event_name","secondaryDimension":"entry_channel",
                         "filters":[{"dimension":"event_name","op":"eq","value":"signup_cta_click"}]})),
        )
        .await;
    let rates: Vec<(String, f64)> = bounce["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["secondary"].as_str().unwrap().to_owned(),
                row["bounceRate"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rates,
        vec![
            ("AI Assistants".into(), 100.0),
            ("Organic Search".into(), 100.0)
        ],
        "{bounce}"
    );

    // More converters: c also lands from Google on /compare/ynab/ and signs up twice; d comes
    // from a newsletter.
    h.insert(&[
        Ev {
            referrer_host: Some("www.google.com"),
            ..ev("2026-10-07T12:00:00Z", "c", "/compare/ynab/", None, None)
        },
        ev(
            "2026-10-07T12:05:00Z",
            "c",
            "/signup/",
            Some("signup"),
            None,
        ),
        ev(
            "2026-10-07T12:06:00Z",
            "c",
            "/signup/",
            Some("signup"),
            None,
        ),
        Ev {
            utm_source: Some("newsletter"),
            utm_medium: Some("email"),
            ..ev("2026-10-07T13:00:00Z", "d", "/pricing/", None, None)
        },
        ev(
            "2026-10-07T13:05:00Z",
            "d",
            "/signup/",
            Some("signup"),
            None,
        ),
        // e also comes from Google, but lands on /blog/ from a tagged campaign link.
        Ev {
            referrer_host: Some("www.google.com"),
            utm_campaign: Some("fall"),
            ..ev("2026-10-07T14:00:00Z", "e", "/blog/", None, None)
        },
        ev(
            "2026-10-07T14:05:00Z",
            "e",
            "/signup/",
            Some("signup"),
            None,
        ),
    ])
    .await;

    // Property values filter both tools.
    let compare_clicks = h
        .call(
            "analytics_summary",
            range(json!({"propertyKey":"cluster",
                         "filters":[{"dimension":"event_property","op":"eq","value":"compare"}]})),
        )
        .await;
    assert_eq!(
        compare_clicks["metrics"]["customEvents"]["current"], 1,
        "{compare_clicks}"
    );
    assert_eq!(compare_clicks["propertyKey"], "cluster");
    let by_page = h
        .call(
            "dimension_report",
            range(json!({"dimension":"event_name","propertyKey":"cluster",
                         "filters":[{"dimension":"event_property","op":"in","value":["templates"]}]})),
        )
        .await;
    assert_eq!(by_page["rows"][0]["value"], "signup_cta_click", "{by_page}");
    assert_eq!(by_page["rows"].as_array().unwrap().len(), 1);
    let unkeyed = h
        .call_raw(
            "analytics_summary",
            range(json!({"filters":[{"dimension":"event_property","op":"eq","value":"compare"}]})),
        )
        .await;
    assert!(unkeyed.to_string().contains("propertyKey"), "{unkeyed}");

    // A goal's conversions by first-touch channel and landing page.
    let created = h
        .call(
            "create_goal",
            json!({"siteId":h.site,"name":"Signup","eventName":"signup"}),
        )
        .await;
    assert!(
        created.get("goal").is_some() || created.get("id").is_some(),
        "{created}"
    );
    let report = h
        .call(
            "conversions_report",
            json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"}),
        )
        .await;
    let goal = &report["goals"][0];
    let pick = |list: &str, field: &str| -> Vec<(String, i64, i64)> {
        goal[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row[field].as_str().unwrap().to_owned(),
                    row["conversions"].as_i64().unwrap(),
                    row["uniqueConverters"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        pick("topChannels", "channel"),
        vec![("Organic Search".into(), 4, 3), ("Email".into(), 1, 1)],
        "{report}"
    );
    assert_eq!(
        pick("topLandingPages", "landingPage"),
        vec![
            ("/compare/ynab/".into(), 3, 2),
            ("/blog/".into(), 1, 1),
            ("/pricing/".into(), 1, 1)
        ]
    );
    assert_eq!(
        pick("topSources", "source"),
        vec![
            ("www.google.com".into(), 3, 2),
            ("newsletter".into(), 1, 1),
            ("www.google.com".into(), 1, 1)
        ]
    );
    let recent = report["recentConversions"].as_array().unwrap();
    assert_eq!(recent[0]["channel"], "Organic Search", "{report}");
    assert_eq!(recent[0]["landingPage"], "/blog/");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn excluded_paths_are_never_collected_and_hostnames_report() {
    const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
    let h = harness_with(plain_state, "UTC").await;
    let (domain, write_key, server_key): (String, uuid::Uuid, uuid::Uuid) =
        sqlx::query_as("SELECT domain,write_key,server_write_key FROM sites WHERE id=$1")
            .bind(h.site)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    let set = |paths: Value| {
        let h = &h;
        async move {
            h.router
                .clone()
                .oneshot(json_request(
                    "PUT",
                    &format!("/api/sites/{}/excluded-paths", h.site),
                    Some(&h.token),
                    json!({"paths":paths}),
                ))
                .await
                .unwrap()
        }
    };
    let browser = |url: String| {
        let h = &h;
        let domain = domain.clone();
        async move {
            let mut request = json_request(
                "POST",
                &format!("/api/collect/{write_key}"),
                None,
                json!({"name":"pageview","url":url}),
            );
            request
                .headers_mut()
                .insert(header::ORIGIN, format!("https://{domain}").parse().unwrap());
            request
                .headers_mut()
                .insert(header::USER_AGENT, CHROME.parse().unwrap());
            request.extensions_mut().insert(ConnectInfo(
                "203.0.113.40:443".parse::<std::net::SocketAddr>().unwrap(),
            ));
            let response = h.router.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let allow = response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .cloned();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert_eq!(status, StatusCode::ACCEPTED, "{url}: {body:?}");
            assert_eq!(
                allow.unwrap(),
                format!("https://{domain}").as_str(),
                "{url}: CORS"
            );
        }
    };
    // Collect once before any rule, so the site's collection settings are cached.
    browser(format!("https://{domain}/pricing/")).await;
    for bad in ["admin", "*", "/x?y=1", "/a b"] {
        assert_eq!(
            set(json!([bad])).await.status(),
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let saved = set(json!(["/admin-*", "/app/*", "/admin-*"])).await;
    assert_eq!(saved.status(), StatusCode::OK);
    let site = body_json(saved.into_body()).await;
    assert_eq!(site["excludedPaths"], json!(["/admin-*", "/app/*"]));

    browser(format!("https://{domain}/admin-google/")).await;
    browser(format!("https://app.{domain}/app/budgets/1")).await;
    browser(format!("https://www.{domain}/blog/")).await;
    // The host is parsed past credentials; an IPv6 literal stays whole.
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,url,path)
         VALUES($1,now(),'v6','v6','https://[2001:db8::1]:8443/x','/x'),
               ($1,now(),'ui','ui','https://user:secret@Docs.Example.com/y','/y')",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();

    let mut server = json_request(
        "POST",
        "/api/ingest",
        None,
        json!({"events":[
            {"eventName":"signup","url":format!("https://{domain}/app/welcome"),
             "clientIp":"203.0.113.41","userAgent":"Mozilla/5.0","idempotencyKey":"exclusion-test-1"},
            {"eventName":"signup","url":format!("https://{domain}/thanks/"),
             "clientIp":"203.0.113.41","userAgent":"Mozilla/5.0","idempotencyKey":"exclusion-test-2"}
        ]}),
    );
    server.headers_mut().insert(
        "x-slimlytics-server-key",
        server_key.to_string().parse().unwrap(),
    );
    server.extensions_mut().insert(ConnectInfo(
        "198.51.100.10:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = h.router.clone().oneshot(server).await.unwrap();
    let status = response.status();
    let counts = body_json(response.into_body()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{counts}");
    assert_eq!(counts["accepted"], 1, "{counts}");
    assert_eq!(counts["excluded"], 1);
    assert_eq!(counts["duplicates"], 0);
    // A batch of only excluded events stores nothing and still succeeds.
    let mut only_excluded = json_request(
        "POST",
        "/api/ingest",
        None,
        json!({"events":[
            {"eventName":"signup","url":format!("https://{domain}/admin-panel"),
             "clientIp":"203.0.113.41","userAgent":"Mozilla/5.0","idempotencyKey":"exclusion-test-3"}
        ]}),
    );
    only_excluded.headers_mut().insert(
        "x-slimlytics-server-key",
        server_key.to_string().parse().unwrap(),
    );
    only_excluded.extensions_mut().insert(ConnectInfo(
        "198.51.100.10:443".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = h.router.clone().oneshot(only_excluded).await.unwrap();
    let status = response.status();
    let counts = body_json(response.into_body()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{counts}");
    assert_eq!(counts["accepted"], 0, "{counts}");
    assert_eq!(counts["excluded"], 1);

    let paths: Vec<String> =
        sqlx::query_scalar("SELECT path FROM events WHERE site_id=$1 ORDER BY path")
            .bind(h.site)
            .fetch_all(&h.pool)
            .await
            .unwrap();
    assert_eq!(paths, vec!["/blog/", "/pricing/", "/thanks/", "/x", "/y"]);

    let today = chrono::Utc::now().date_naive().to_string();
    let hosts = h
        .call(
            "dimension_report",
            json!({"siteId":h.site,"from":today,"to":today,"dimension":"hostname"}),
        )
        .await;
    let mut values: Vec<String> = hosts["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap().to_owned())
        .collect();
    values.sort();
    let mut expected = vec![
        domain.clone(),
        format!("www.{domain}"),
        "[2001:db8::1]".to_owned(),
        "docs.example.com".to_owned(),
    ];
    expected.sort();
    assert_eq!(values, expected, "{hosts}");

    let listed = h.call("list_sites", json!({})).await;
    let listed = listed["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|site| site["id"] == json!(h.site))
        .unwrap()
        .clone();
    assert_eq!(listed["excludedPaths"], json!(["/admin-*", "/app/*"]));

    // Clearing the rules applies at once: the page is collected again.
    assert_eq!(set(json!([])).await.status(), StatusCode::OK);
    browser(format!("https://{domain}/admin-google/")).await;
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM events WHERE site_id=$1 AND path='/admin-google/'",
    )
    .bind(h.site)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(stored, 1);
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn likely_automated_traffic_is_split_from_people_and_declared_bots() {
    let h = harness_with(plain_state, "UTC").await;
    h.insert(&[
        Ev {
            at: "2026-10-07T12:00:00Z",
            visitor: "person",
            path: "/",
            ..Default::default()
        },
        Ev {
            at: "2026-10-07T12:01:00Z",
            visitor: "person",
            path: "/pricing/",
            ..Default::default()
        },
    ])
    .await;
    // A browser on a hosting network, and a crawler that names itself.
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,url,path,traffic_class,
           bot_reason,automation_name,automation_category)
         VALUES
           ($1,'2026-10-07T13:00:00Z','dc1','dc1','https://example.com/newsletter/','/newsletter/',
            'bot','datacenter','Amazon AWS',NULL),
           ($1,'2026-10-07T13:00:00Z','dc2','dc2','https://example.com/contact/','/contact/',
            'bot','datacenter','Hetzner',NULL),
           ($1,'2026-10-07T13:00:00Z','wd','wd','https://example.com/','/',
            'bot','webdriver',NULL,NULL),
           ($1,'2026-10-07T13:00:00Z','gb','gb','https://example.com/','/',
            'bot',NULL,'Googlebot','crawler')",
    )
    .bind(h.site)
    .execute(&h.pool)
    .await
    .unwrap();
    let range = |extra: Value| {
        let mut arguments = json!({"siteId":h.site,"from":"2026-10-07","to":"2026-10-07"});
        for (key, value) in extra.as_object().unwrap() {
            arguments[key] = value.clone();
        }
        arguments
    };
    let people = h.call("analytics_summary", range(json!({}))).await;
    assert_eq!(people["metrics"]["pageViews"]["current"], 2, "{people}");
    assert_eq!(people["traffic"], "human");
    let breakdown = &people["trafficBreakdown"];
    assert_eq!(breakdown["human"]["pageViews"], 2, "{breakdown}");
    assert_eq!(breakdown["likelyAutomated"]["pageViews"], 3);
    assert_eq!(breakdown["likelyAutomated"]["visitors"], 3);
    assert_eq!(breakdown["likelyAutomated"]["byReason"]["datacenter"], 2);
    assert_eq!(breakdown["likelyAutomated"]["byReason"]["webdriver"], 1);
    assert_eq!(breakdown["declaredBots"]["pageViews"], 1);

    let suspected = h
        .call("analytics_summary", range(json!({"traffic":"suspected"})))
        .await;
    assert_eq!(
        suspected["metrics"]["pageViews"]["current"], 5,
        "{suspected}"
    );
    assert_eq!(suspected["evidence"]["trafficClass"], "suspected");

    let classes = h
        .call(
            "dimension_report",
            range(json!({"dimension":"traffic_class","traffic":"all"})),
        )
        .await;
    let rows: std::collections::BTreeMap<String, i64> = classes["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["value"].as_str().unwrap().to_owned(),
                row["views"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows["human"], 2, "{classes}");
    assert_eq!(rows["likely automated"], 3);
    assert_eq!(rows["declared bot"], 1);

    let automation = h
        .call(
            "dimension_report",
            range(json!({"dimension":"automation","traffic":"suspected",
                         "filters":[{"dimension":"traffic_class","op":"eq","value":"likely automated"}]})),
        )
        .await;
    let names: Vec<&str> = automation["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["datacenter: Amazon AWS", "datacenter: Hetzner", "webdriver"],
        "{automation}"
    );

    let refused = h
        .call_raw("analytics_summary", range(json!({"traffic":"bots"})))
        .await;
    assert!(refused.to_string().contains("traffic must be"), "{refused}");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn browsers_on_hosting_networks_are_collected_as_likely_automated() {
    const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
    let h = harness_with(
        |pool| {
            plain_state(pool).with_asn(AsnDb::fixed(vec![
                (
                    "203.0.113.50".parse().unwrap(),
                    16509,
                    "Amazon.com, Inc.".into(),
                ),
                (
                    "203.0.113.51".parse().unwrap(),
                    13335,
                    "Cloudflare, Inc.".into(),
                ),
                (
                    "203.0.113.52".parse().unwrap(),
                    7922,
                    "Comcast Cable".into(),
                ),
            ]))
        },
        "UTC",
    )
    .await;
    let (domain, write_key): (String, uuid::Uuid) =
        sqlx::query_as("SELECT domain,write_key FROM sites WHERE id=$1")
            .bind(h.site)
            .fetch_one(&h.pool)
            .await
            .unwrap();
    for ip in [
        "203.0.113.50",
        "203.0.113.51",
        "203.0.113.52",
        "203.0.113.53",
    ] {
        let mut request = json_request(
            "POST",
            &format!("/api/collect/{write_key}"),
            None,
            json!({"name":"pageview","url":format!("https://{domain}/{ip}")}),
        );
        request
            .headers_mut()
            .insert(header::ORIGIN, format!("https://{domain}").parse().unwrap());
        request
            .headers_mut()
            .insert(header::USER_AGENT, CHROME.parse().unwrap());
        request.extensions_mut().insert(ConnectInfo(
            format!("{ip}:443").parse::<std::net::SocketAddr>().unwrap(),
        ));
        let response = h.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
    }
    let stored: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT path,traffic_class::text,bot_reason,automation_name FROM events
         WHERE site_id=$1 ORDER BY path",
    )
    .bind(h.site)
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(
        stored,
        vec![
            (
                "/203.0.113.50".into(),
                "bot".into(),
                Some("datacenter".into()),
                Some("Amazon AWS".into())
            ),
            // A content-delivery relay (iCloud Private Relay and similar) stays human.
            ("/203.0.113.51".into(), "human".into(), None, None),
            ("/203.0.113.52".into(), "human".into(), None, None),
            ("/203.0.113.53".into(), "human".into(), None, None),
        ]
    );
}
