use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate};
use serde_json::Value;
use slimlytics_backend::search_console::{
    expected_ctr, landing_path, search_landings, LandingInputs, LandingThresholds, OrganicLanding,
    QueryPage,
};

fn day(offset: i64) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, 1).unwrap() + Duration::days(offset)
}

fn pair(query: &str, page: &str, clicks: f64, impressions: f64, position: f64) -> QueryPage {
    QueryPage {
        query: query.into(),
        page: page.into(),
        clicks,
        impressions,
        position: Some(position),
        ranked_impressions: impressions,
    }
}

fn landing(path: &str, sessions: f64, converting: f64) -> OrganicLanding {
    OrganicLanding {
        path: path.into(),
        sessions,
        converting_sessions: converting,
    }
}

struct Fixture {
    connected: bool,
    pairs: Vec<QueryPage>,
    landings: Vec<OrganicLanding>,
    page_daily_clicks: Vec<(String, NaiveDate, f64)>,
    daily_conversions: BTreeMap<NaiveDate, f64>,
    covered: BTreeSet<NaiveDate>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            connected: true,
            pairs: Vec::new(),
            landings: Vec::new(),
            page_daily_clicks: Vec::new(),
            daily_conversions: BTreeMap::new(),
            covered: (0..28).map(day).collect(),
        }
    }
}

fn run(fixture: &Fixture) -> Value {
    search_landings(
        &LandingInputs {
            connected: fixture.connected,
            pairs: &fixture.pairs,
            landings: &fixture.landings,
            page_daily_clicks: &fixture.page_daily_clicks,
            daily_conversions: &fixture.daily_conversions,
            covered: &fixture.covered,
        },
        day(0),
        day(27),
        &LandingThresholds::default(),
    )
}

fn list<'a>(report: &'a Value, key: &str) -> &'a Vec<Value> {
    report[key].as_array().unwrap()
}

#[test]
fn landing_paths_come_from_search_urls_without_query_or_credentials() {
    assert_eq!(
        landing_path("https://x.test/blog/post/?token=secret#top").as_deref(),
        Some("/blog/post")
    );
    assert_eq!(landing_path("https://x.test/").as_deref(), Some("/"));
    assert_eq!(landing_path("https://user:pw@x.test/a"), None);
    assert_eq!(landing_path("javascript:alert(1)"), None);
    assert_eq!(landing_path("not a url"), None);
}

#[test]
fn sparse_baselines_and_queries_are_private() {
    let mut fixture = Fixture {
        landings: vec![landing("/buy", 3.0, 1.0)],
        pairs: vec![pair("rare", "https://x.test/buy", 1.0, 1.0, 2.0)],
        ..Fixture::default()
    };
    assert!(run(&fixture)["baselineConversionRate"].is_null());
    fixture.landings = vec![landing("/buy", 40.0, 8.0), landing("/other", 40.0, 0.0)];
    let report = run(&fixture);
    assert!(!report.to_string().contains("rare"));
    assert!(report["valuableLandings"][0]["searchClicks"].is_null());
}

#[test]
fn canonical_pages_merge_before_ranking() {
    let fixture = Fixture {
        pairs: vec![
            pair("widgets", "https://X.test:443/a", 1.0, 120.0, 6.0),
            pair("widgets", "https://x.test/a?v=2", 0.0, 40.0, 2.0),
        ],
        ..Fixture::default()
    };
    let report = run(&fixture);
    assert!(list(&report, "competingPages").is_empty());
    let weak = list(&report, "weakLandings");
    assert_eq!(weak.len(), 1);
    assert_eq!(weak[0]["position"], 5.0);
    assert_eq!(weak[0]["impressions"], 160.0);
    assert_eq!(weak[0]["clicks"], 1.0);
}

#[test]
fn competing_pages_need_meaningful_shares_and_estimate_consolidated_clicks() {
    let fixture = Fixture {
        pairs: vec![
            pair("blue widgets", "https://x.test/widgets", 20.0, 600.0, 6.0),
            pair("blue widgets", "https://x.test/blog/blue", 5.0, 400.0, 9.0),
            // Under the share floor: not a competitor.
            pair("blue widgets", "https://x.test/misc", 0.0, 20.0, 30.0),
            // One page only: no competition.
            pair("red widgets", "https://x.test/red", 10.0, 500.0, 5.0),
            // Two pages but too few impressions for the query.
            pair("rare", "https://x.test/a", 0.0, 30.0, 5.0),
            pair("rare", "https://x.test/b", 0.0, 30.0, 6.0),
        ],
        ..Fixture::default()
    };
    let report = run(&fixture);
    let competing = list(&report, "competingPages");
    assert_eq!(competing.len(), 1);
    let item = &competing[0];
    assert_eq!(item["query"], "blue widgets");
    assert_eq!(item["impressions"], 1020.0);
    let pages: Vec<_> = item["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["page"].as_str().unwrap())
        .collect();
    assert_eq!(
        pages,
        ["https://x.test/widgets", "https://x.test/blog/blue"]
    );
    assert_eq!(item["primaryPage"], "https://x.test/widgets");
    let expected = 1020.0 * expected_ctr(6.0) - 25.0;
    let estimate = &item["estimate"];
    assert!((estimate["incrementalClicks"].as_f64().unwrap() - expected).abs() < 1e-9);
    assert_eq!(estimate["assumedPosition"], 6.0);
    assert!((estimate["assumedCtr"].as_f64().unwrap() - expected_ctr(6.0)).abs() < 1e-12);
    assert!(estimate["method"].as_str().unwrap().contains("benchmark"));
}

#[test]
fn weak_landing_matches_are_far_below_expected_ctr_and_flag_unrelated_paths() {
    let fixture = Fixture {
        pairs: vec![
            // Position 5 expects 5% CTR; 0.5% is well under half of that.
            pair("pricing plans", "https://x.test/about", 2.0, 400.0, 5.0),
            // Below expectations, but not by half.
            pair("pricing", "https://x.test/pricing", 15.0, 400.0, 5.0),
            // Too deep to judge the landing page.
            pair("deep", "https://x.test/other", 0.0, 400.0, 35.0),
            // Too few impressions.
            pair("tiny", "https://x.test/other", 0.0, 50.0, 5.0),
        ],
        ..Fixture::default()
    };
    let report = run(&fixture);
    let weak = list(&report, "weakLandings");
    assert_eq!(weak.len(), 1, "{weak:?}");
    let item = &weak[0];
    assert_eq!(item["query"], "pricing plans");
    assert_eq!(item["page"], "https://x.test/about");
    assert_eq!(item["queryTermsInPath"], false);
    let reasons: Vec<_> = item["reasons"].as_array().unwrap().iter().collect();
    assert!(reasons.contains(&&Value::from("ctrBelowExpected")));
    assert!(reasons.contains(&&Value::from("queryTermsNotInPath")));
    let expected = 400.0 * (expected_ctr(5.0) - 0.005);
    assert!(
        (item["estimate"]["incrementalClicks"].as_f64().unwrap() - expected).abs() < 1e-9,
        "{item}"
    );
}

#[test]
fn valuable_landings_use_attributable_sessions_and_suppress_sparse_pages() {
    let fixture = Fixture {
        pairs: vec![
            pair("buy widgets", "https://x.test/buy?utm=1", 40.0, 900.0, 3.0),
            pair("widget guide", "https://x.test/buy", 5.0, 300.0, 8.0),
        ],
        landings: vec![
            landing("/buy", 100.0, 12.0),
            // Above the floors, but below the baseline rate.
            landing("/blog", 200.0, 6.0),
            // Too few sessions to publish a rate.
            landing("/tiny", 8.0, 4.0),
            // Enough sessions but too few conversions.
            landing("/meh", 60.0, 2.0),
        ],
        ..Fixture::default()
    };
    let report = run(&fixture);
    let valuable = list(&report, "valuableLandings");
    let paths: Vec<_> = valuable
        .iter()
        .map(|v| v["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["/buy"]);
    let buy = &valuable[0];
    assert_eq!(buy["attribution"], "sameSessionGoalCompletion");
    assert_eq!(buy["organicSessions"], 100.0);
    assert_eq!(buy["convertingSessions"], 12.0);
    assert!((buy["conversionRate"].as_f64().unwrap() - 0.12).abs() < 1e-12);
    // Baseline over every organic landing session, including suppressed pages.
    let baseline = 24.0 / 368.0;
    assert!((report["baselineConversionRate"].as_f64().unwrap() - baseline).abs() < 1e-12);
    assert!((buy["lift"].as_f64().unwrap() - (0.12 / baseline - 1.0)).abs() < 1e-9);
    assert_eq!(buy["searchClicks"], 45.0);
    assert_eq!(buy["topQueries"][0]["query"], "buy widgets");
    assert_eq!(report["suppressed"]["valuableLandings"], 2);
    // /blog converts below the baseline: published nowhere as valuable.
    assert!(!paths.contains(&"/blog"));
    // Sparse pages never leak a rate anywhere in the report.
    assert!(!report.to_string().contains("/tiny"));
}

#[test]
fn correlations_require_observed_page_days_and_goals_on_those_days() {
    let mut fixture = Fixture {
        daily_conversions: [(day(0), 4.0), (day(20), 10.0)].into(),
        page_daily_clicks: (0..13)
            .map(|i| ("https://x.test/a".into(), day(i), i as f64))
            .collect(),
        ..Fixture::default()
    };
    assert!(list(&run(&fixture), "correlations").is_empty());
    fixture
        .page_daily_clicks
        .push(("https://x.test/a".into(), day(13), 0.0));
    assert!(list(&run(&fixture), "correlations").is_empty());
    fixture.daily_conversions.insert(day(13), 1.0);
    let item = &run(&fixture)["correlations"][0];
    assert_eq!(item["days"], 14);
    assert_eq!(item["siteConversions"], 5.0);
    assert_eq!(item["searchClicks"], 78.0);
}

#[test]
fn correlations_are_separate_from_attribution_and_need_enough_days() {
    let mut daily_conversions = BTreeMap::new();
    let mut page_daily_clicks = Vec::new();
    for offset in 0..28 {
        let clicks = (offset % 7) as f64 + 1.0;
        page_daily_clicks.push(("https://x.test/buy".to_owned(), day(offset), clicks));
        // Too few clicks overall to correlate.
        if offset == 3 {
            page_daily_clicks.push(("https://x.test/quiet".to_owned(), day(offset), 2.0));
        }
        daily_conversions.insert(day(offset), clicks * 2.0);
    }
    let fixture = Fixture {
        page_daily_clicks: page_daily_clicks.clone(),
        daily_conversions: daily_conversions.clone(),
        ..Fixture::default()
    };
    let report = run(&fixture);
    let correlations = list(&report, "correlations");
    assert_eq!(correlations.len(), 1, "{correlations:?}");
    assert_eq!(correlations[0]["page"], "https://x.test/buy");
    assert_eq!(correlations[0]["kind"], "aggregateCorrelation");
    assert_eq!(correlations[0]["days"], 28);
    assert!((correlations[0]["coefficient"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!(list(&report, "valuableLandings").is_empty());
    assert_eq!(report["suppressed"]["correlations"], 1);

    // With too few covered days nothing is correlated.
    let sparse = Fixture {
        page_daily_clicks,
        daily_conversions,
        covered: (0..10).map(day).collect(),
        ..Fixture::default()
    };
    let report = run(&sparse);
    assert!(list(&report, "correlations").is_empty());
    assert_eq!(
        report["checks"]["correlations"]["reason"],
        "insufficientDays"
    );
}

#[test]
fn disconnected_search_data_is_not_evaluated_but_attribution_still_is() {
    let fixture = Fixture {
        connected: false,
        landings: vec![landing("/buy", 100.0, 12.0), landing("/blog", 200.0, 4.0)],
        ..Fixture::default()
    };
    let report = run(&fixture);
    assert_eq!(report["checks"]["competingPages"]["evaluated"], false);
    assert_eq!(report["checks"]["competingPages"]["reason"], "notConnected");
    assert_eq!(report["checks"]["weakLandings"]["reason"], "notConnected");
    assert_eq!(report["checks"]["valuableLandings"]["evaluated"], true);
    assert_eq!(list(&report, "valuableLandings")[0]["path"], "/buy");
    assert!(list(&report, "valuableLandings")[0]["searchClicks"].is_null());
    assert!(report["assumptions"]["ctrCurve"].is_array());
}

#[cfg(test)]
mod database {
    use axum::{
        body::{to_bytes, Body},
        http::{header, Request, StatusCode},
        Router,
    };
    use chrono::{Duration, Utc};
    use serde_json::{json, Value};
    use slimlytics_backend::{app, AppState};
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;
    use uuid::Uuid;

    fn random_secret() -> String {
        format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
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

    fn request(method: &str, uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        builder.body(Body::from(body.to_string())).unwrap()
    }

    async fn register(router: &Router) -> String {
        let email = format!("{}@example.test", Uuid::new_v4().simple());
        let (status, body) = send(
            router,
            request(
                "POST",
                "/api/auth/register",
                None,
                json!({"email": email, "password": random_secret()}),
            ),
        )
        .await;
        assert!(status.is_success(), "{status}: {body}");
        body["token"].as_str().unwrap().to_owned()
    }

    /// Organic landings are attributed from same-session goal completions, competing pages come
    /// from cached Search Console rows, and only site members can read either.
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn reports_search_landings_with_attribution_and_permissions() {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
        let pool = PgPoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!("../migrations").run(&pool).await.unwrap();
        // Google totals use all impressions as ranked, unlike Bing.
        let required: bool = sqlx::query_scalar(
            "SELECT attnotnull FROM pg_attribute WHERE attrelid='search_console_metrics'::regclass AND attname='position'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(
            required,
            "nullable positions require a filtered denominator"
        );
        let router = app(AppState::new(
            pool.clone(),
            random_secret(),
            random_secret().into_bytes(),
        ));
        let owner = register(&router).await;
        let stranger = register(&router).await;
        let domain = format!("{}.example.test", Uuid::new_v4().simple());
        let (status, site) = send(
            &router,
            request(
                "POST",
                "/api/sites",
                Some(&owner),
                json!({"name": domain, "domain": domain, "timezone": "UTC"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{site}");
        let site_id: Uuid = site["id"].as_str().unwrap().parse().unwrap();
        let connected_by: Uuid =
            sqlx::query_scalar("SELECT user_id FROM site_memberships WHERE site_id=$1 LIMIT 1")
                .bind(site_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO search_console_integrations(site_id,property_url,refresh_token_encrypted,connected_by)
             VALUES ($1,'sc-domain:example.test',$2,$3)",
        )
        .bind(site_id)
        .bind(random_secret())
        .bind(connected_by)
        .execute(&pool)
        .await
        .unwrap();
        let goal: Uuid = sqlx::query_scalar(
            "INSERT INTO goals(site_id,name,event_name) VALUES ($1,'Signup','signup') RETURNING id",
        )
        .bind(site_id)
        .fetch_one(&pool)
        .await
        .unwrap();

        let to = Utc::now().date_naive() - Duration::days(3);
        let from = to - Duration::days(27);
        for offset in 0..28 {
            let date = from + Duration::days(offset);
            for (query, page, clicks, impressions, position) in [
                (
                    "blue widgets",
                    "https://x.test/buy",
                    1.0 + (offset % 2) as f64,
                    15.0,
                    6.0,
                ),
                ("blue widgets", "https://x.test/buy?v=2", 1.0, 15.0, 6.0),
                (
                    "blue widgets",
                    "https://x.test/blog/blue?token=hidden",
                    0.5,
                    20.0,
                    9.0,
                ),
            ] {
                sqlx::query(
                    "INSERT INTO search_console_metrics(site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position)
                     VALUES ($1,$2,$3,$4,'usa','DESKTOP',$5,$6,$5/$6,$7)",
                )
                .bind(site_id)
                .bind(date)
                .bind(query)
                .bind(page)
                .bind(clicks)
                .bind(impressions)
                .bind(position)
                .execute(&pool)
                .await
                .unwrap();
            }
        }

        // 40 organic sessions land on /buy, every fifth converts; a direct session that converts
        // is never attributed to search.
        let start = from.and_hms_opt(12, 0, 0).unwrap().and_utc();
        for n in 0..42 {
            let session = Uuid::new_v4().simple().to_string();
            let organic = n != 40;
            // First goal is in the UTC attribution period but on the prior Pacific day.
            let at = if n == 0 {
                start - Duration::hours(10)
            } else {
                start + Duration::minutes(n)
            };
            let landing: Uuid = sqlx::query_scalar(
                "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,url,path,referrer,referrer_host)
                 VALUES ($1,$2,$3,$3,'https://x.test/buy','/buy',$4,$5) RETURNING id",
            )
            .bind(site_id)
            .bind(at)
            .bind(&session)
            .bind(organic.then_some("https://www.google.com/"))
            .bind(organic.then_some("www.google.com"))
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(!landing.is_nil());
            if n == 41 {
                sqlx::query("UPDATE events SET path='/other' WHERE id=$1")
                    .bind(landing)
                    .execute(&pool)
                    .await
                    .unwrap();
            }
            if n % 5 == 0 {
                let event: Uuid = sqlx::query_scalar(
                    "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path)
                     VALUES ($1,$2,$3,$3,'signup','https://x.test/buy','/buy') RETURNING id",
                )
                .bind(site_id)
                .bind(at + Duration::seconds(30))
                .bind(&session)
                .fetch_one(&pool)
                .await
                .unwrap();
                sqlx::query(
                    "INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at)
                     VALUES ($1,$2,$3,$4,$5)",
                )
                .bind(goal)
                .bind(event)
                .bind(site_id)
                .bind(&session)
                .bind(at + Duration::seconds(30))
                .execute(&pool)
                .await
                .unwrap();
            }
        }

        let uri = format!("/api/sites/{site_id}/reports/search-landings?from={from}&to={to}");
        let (status, body) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["competingPages"][0]["query"], "blue widgets");
        assert_eq!(
            body["competingPages"][0]["pages"][1]["page"],
            "https://x.test/blog/blue"
        );
        assert!(!body.to_string().contains("hidden"));
        let buy = &body["valuableLandings"][0];
        assert_eq!(buy["path"], "/buy");
        assert_eq!(buy["organicSessions"], 40.0);
        assert_eq!(buy["convertingSessions"], 8.0);
        assert_eq!(buy["searchClicks"], 70.0);
        assert_eq!(body["correlations"][0]["siteConversions"], 8.0);
        // Reclassifying five completions leaves fewer than five human goals.
        sqlx::query(
            "UPDATE events SET traffic_class=CASE WHEN occurred_at < $2 THEN 'bot'::traffic_class ELSE 'internal'::traffic_class END
             WHERE site_id=$1 AND event_name='signup' AND occurred_at < $3",
        )
        .bind(site_id)
        .bind(start + Duration::minutes(10))
        .bind(start + Duration::minutes(21))
        .execute(&pool)
        .await
        .unwrap();
        let (status, filtered) =
            send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            filtered["checks"]["correlations"]["reason"],
            "insufficientConversions"
        );
        assert_eq!(filtered["correlations"], json!([]));

        let (status, _) = send(&router, request("GET", &uri, Some(&stranger), Value::Null)).await;
        assert!(
            matches!(status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN),
            "{status}"
        );
        let (status, _) = send(&router, request("GET", &uri, None, Value::Null)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let reversed = format!("/api/sites/{site_id}/reports/search-landings?from={to}&to={from}");
        let (status, _) = send(
            &router,
            request("GET", &reversed, Some(&owner), Value::Null),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        sqlx::query("DELETE FROM sites WHERE id=$1")
            .bind(site_id)
            .execute(&pool)
            .await
            .unwrap();
    }
}
