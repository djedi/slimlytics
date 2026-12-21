use std::collections::BTreeSet;

use chrono::{Duration, NaiveDate};
use serde_json::Value;
use slimlytics_backend::search_console::{
    expected_ctr, previous_period, seo_opportunities, SeoKind, SeoMetric, SeoSource, SeoThresholds,
};

fn day(offset: i64) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, 1).unwrap() + Duration::days(offset)
}

/// Current period is days 28..=55, previous is days 0..=27.
fn current() -> (NaiveDate, NaiveDate) {
    (day(28), day(55))
}

fn all_days() -> BTreeSet<NaiveDate> {
    (0..56).map(day).collect()
}

fn metric(
    kind: SeoKind,
    offset: i64,
    value: &str,
    clicks: f64,
    impressions: f64,
    position: f64,
) -> SeoMetric {
    SeoMetric {
        kind,
        date: day(offset),
        value: value.into(),
        clicks,
        impressions,
        position: Some(position),
        ranked_impressions: impressions,
    }
}

/// One row per day over `days`, splitting totals evenly.
fn daily(
    kind: SeoKind,
    days: std::ops::Range<i64>,
    value: &str,
    clicks: f64,
    impressions: f64,
    position: f64,
) -> Vec<SeoMetric> {
    let n = (days.end - days.start) as f64;
    days.map(|d| metric(kind, d, value, clicks / n, impressions / n, position))
        .collect()
}

fn run(metrics: &[SeoMetric], covered: &BTreeSet<NaiveDate>) -> Value {
    let (from, to) = current();
    seo_opportunities(
        SeoSource::Google,
        true,
        metrics,
        covered,
        from,
        to,
        &SeoThresholds::default(),
    )
}

fn names(report: &Value, list: &str, key: &str) -> Vec<String> {
    report[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[key].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn previous_period_is_the_matched_window_before_the_range() {
    assert_eq!(previous_period(day(28), day(55)), (day(0), day(27)));
    assert_eq!(previous_period(day(10), day(10)), (day(9), day(9)));
}

#[test]
fn expected_ctr_falls_with_position_and_interpolates() {
    assert!(expected_ctr(1.0) > expected_ctr(3.0));
    assert!(expected_ctr(4.0) > expected_ctr(15.0));
    let mid = expected_ctr(4.5);
    assert!(mid < expected_ctr(4.0) && mid > expected_ctr(5.0));
    assert!(expected_ctr(40.0) > 0.0);
}

#[test]
fn quick_wins_need_positions_4_to_15_meaningful_impressions_and_a_ctr_gap() {
    let mut metrics = Vec::new();
    metrics.extend(daily(
        SeoKind::Query,
        28..56,
        "striking distance",
        2.0,
        900.0,
        7.0,
    ));
    metrics.extend(daily(
        SeoKind::Query,
        28..56,
        "already top",
        1.0,
        900.0,
        2.0,
    ));
    metrics.extend(daily(
        SeoKind::Query,
        28..56,
        "page three",
        0.0,
        900.0,
        24.0,
    ));
    metrics.extend(daily(SeoKind::Query, 28..56, "too rare", 0.0, 40.0, 8.0));
    metrics.extend(daily(
        SeoKind::Query,
        28..56,
        "already clicked",
        300.0,
        900.0,
        6.0,
    ));
    let report = run(&metrics, &all_days());

    assert_eq!(
        names(&report, "quickWins", "query"),
        vec!["striking distance"]
    );
    let win = &report["quickWins"][0];
    assert_eq!(win["impressions"].as_f64().unwrap().round(), 900.0);
    assert!((win["position"].as_f64().unwrap() - 7.0).abs() < 1e-9);
    let gap = win["ctrGap"].as_f64().unwrap();
    assert!((gap - (expected_ctr(7.0) - 2.0 / 900.0)).abs() < 1e-9);
    assert!((win["potentialClicks"].as_f64().unwrap() - gap * 900.0).abs() < 1e-6);
    assert_eq!(win["evidence"]["coveredDays"], 28);
    assert_eq!(report["checks"]["quickWins"]["evaluated"], true);
    assert_eq!(report["thresholds"]["minImpressions"], 100.0);
}

#[test]
fn rising_queries_compare_matched_periods_and_never_invent_a_previous_zero() {
    let mut metrics = Vec::new();
    metrics.extend(daily(SeoKind::Query, 0..28, "rising", 5.0, 200.0, 9.0));
    metrics.extend(daily(SeoKind::Query, 28..56, "rising", 15.0, 600.0, 6.0));
    metrics.extend(daily(SeoKind::Query, 0..28, "flat", 5.0, 500.0, 9.0));
    metrics.extend(daily(SeoKind::Query, 28..56, "flat", 5.0, 520.0, 9.0));
    metrics.extend(daily(SeoKind::Query, 28..56, "brand new", 5.0, 300.0, 20.0));
    let report = run(&metrics, &all_days());

    let rising = names(&report, "risingQueries", "query");
    assert_eq!(rising, vec!["rising", "brand new"]);
    let first = &report["risingQueries"][0];
    assert_eq!(
        first["previousImpressions"].as_f64().unwrap().round(),
        200.0
    );
    assert!((first["growth"].as_f64().unwrap() - 2.0).abs() < 1e-9);
    let new = &report["risingQueries"][1];
    assert!(new["previousImpressions"].is_null(), "{new}");
    assert!(new["growth"].is_null());
    assert_eq!(new["increasePerDay"], Value::Null);
    assert_eq!(new["previouslyReported"], false);
}

#[test]
fn comparisons_are_withheld_when_either_period_is_poorly_covered() {
    let mut metrics = Vec::new();
    // Only 5 days of the previous period were synced.
    metrics.extend(daily(
        SeoKind::Page,
        23..28,
        "https://x.test/old",
        50.0,
        900.0,
        5.0,
    ));
    metrics.extend(daily(SeoKind::Query, 23..28, "rising", 1.0, 10.0, 9.0));
    metrics.extend(daily(SeoKind::Query, 28..56, "rising", 15.0, 600.0, 6.0));
    let covered: BTreeSet<NaiveDate> = (23..56).map(day).collect();
    let report = run(&metrics, &covered);

    assert_eq!(report["comparable"], false);
    assert_eq!(report["coverage"]["previous"]["coveredDays"], 5);
    assert_eq!(report["coverage"]["previous"]["days"], 28);
    assert_eq!(report["coverage"]["current"]["coveredDays"], 28);
    for check in ["risingQueries", "decayingPages", "inactivePages"] {
        assert_eq!(report["checks"][check]["evaluated"], false, "{check}");
        assert_eq!(report["checks"][check]["reason"], "insufficientCoverage");
        assert!(report[check].as_array().unwrap().is_empty(), "{check}");
    }
}

#[test]
fn sustained_decay_needs_both_halves_down_and_uses_per_covered_day_rates() {
    let mut metrics = Vec::new();
    // Steady 10 clicks/day before, 4/day in both halves after: sustained decay.
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/decay",
        280.0,
        4000.0,
        5.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        28..56,
        "https://x.test/decay",
        112.0,
        3000.0,
        7.0,
    ));
    // Dip in the first half, recovered in the second: not sustained.
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/blip",
        280.0,
        4000.0,
        5.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        28..42,
        "https://x.test/blip",
        28.0,
        1000.0,
        5.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        42..56,
        "https://x.test/blip",
        140.0,
        2000.0,
        5.0,
    ));
    // Too few clicks to judge.
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/tiny",
        10.0,
        400.0,
        5.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        28..56,
        "https://x.test/tiny",
        1.0,
        400.0,
        5.0,
    ));
    // The current period misses three days; rates are per covered day, so no false decay.
    let mut covered = all_days();
    for gap in [50, 51, 52] {
        covered.remove(&day(gap));
    }
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/steady",
        280.0,
        4000.0,
        5.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        28..56,
        "https://x.test/steady",
        280.0,
        4000.0,
        5.0,
    ));
    // Search Console has no rows at all for days it has not synced.
    metrics.retain(|m| covered.contains(&m.date));
    let report = run(&metrics, &covered);

    assert_eq!(report["comparable"], true);
    assert_eq!(
        names(&report, "decayingPages", "page"),
        vec!["https://x.test/decay"]
    );
    let decay = &report["decayingPages"][0];
    assert!((decay["previousClicksPerDay"].as_f64().unwrap() - 10.0).abs() < 1e-9);
    assert!((decay["clicksPerDay"].as_f64().unwrap() - 4.0).abs() < 1e-9);
    assert!((decay["change"].as_f64().unwrap() + 0.6).abs() < 1e-9);
    assert!(decay["firstHalfClicksPerDay"].as_f64().is_some());
    assert!(decay["secondHalfClicksPerDay"].as_f64().is_some());
}

#[test]
fn inactive_pages_had_impressions_before_and_none_reported_in_a_covered_period() {
    let mut metrics = Vec::new();
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/gone",
        30.0,
        600.0,
        8.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        0..28,
        "https://x.test/rare",
        0.0,
        10.0,
        8.0,
    ));
    metrics.extend(daily(
        SeoKind::Page,
        0..56,
        "https://x.test/live",
        30.0,
        600.0,
        8.0,
    ));
    let report = run(&metrics, &all_days());

    assert_eq!(
        names(&report, "inactivePages", "page"),
        vec!["https://x.test/gone"]
    );
    let gone = &report["inactivePages"][0];
    assert!(gone["impressions"].is_null(), "missing is not zero: {gone}");
    assert_eq!(gone["lastSeen"], day(27).to_string());
    assert_eq!(gone["previousImpressions"].as_f64().unwrap().round(), 600.0);
}

#[test]
fn a_disconnected_or_empty_source_is_not_evaluated_rather_than_reported_as_zero() {
    let (from, to) = current();
    let report = seo_opportunities(
        SeoSource::Bing,
        false,
        &[],
        &BTreeSet::new(),
        from,
        to,
        &SeoThresholds::default(),
    );
    assert_eq!(report["source"], "bing");
    assert_eq!(report["connected"], false);
    assert_eq!(report["checks"]["quickWins"]["evaluated"], false);
    assert_eq!(report["checks"]["quickWins"]["reason"], "notConnected");

    let empty = seo_opportunities(
        SeoSource::Google,
        true,
        &[],
        &BTreeSet::new(),
        from,
        to,
        &SeoThresholds::default(),
    );
    assert_eq!(empty["checks"]["quickWins"]["reason"], "noData");
    assert_eq!(empty["coverage"]["current"]["coveredDays"], 0);
}

#[test]
fn bing_rows_without_a_ranked_position_are_not_quick_wins() {
    let mut row = metric(SeoKind::Query, 30, "unranked", 0.0, 900.0, 0.0);
    row.position = None;
    row.ranked_impressions = 0.0;
    let (from, to) = current();
    let report = seo_opportunities(
        SeoSource::Bing,
        true,
        &[row],
        &all_days(),
        from,
        to,
        &SeoThresholds::default(),
    );
    assert!(report["quickWins"].as_array().unwrap().is_empty());
}

#[test]
fn totals_alone_do_not_prove_page_coverage() {
    let rows = [metric(SeoKind::Page, 1, "https://x.test/a", 2., 150., 7.)];
    let r = seo_opportunities(
        SeoSource::Bing,
        true,
        &rows,
        &all_days(),
        day(28),
        day(55),
        &SeoThresholds::default(),
    );
    assert_eq!(r["checks"]["inactivePages"]["evaluated"], false);
    assert_eq!(r["inactivePages"], serde_json::json!([]));
}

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

    /// The endpoint reads cached Search Console and Bing rows, reports each engine separately
    /// with coverage for both matched periods, and only to members of the site.
    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn reports_opportunities_per_engine_with_coverage_and_permissions() {
        let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
        let pool = PgPoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!("../migrations").run(&pool).await.unwrap();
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

        let to = Utc::now().date_naive() - Duration::days(3);
        let from = to - Duration::days(27);
        for offset in 0..56 {
            let date = from - Duration::days(28) + Duration::days(offset);
            let current = offset >= 28;
            for (query, page, clicks, impressions, position) in [
                ("striking distance", "https://x.test/a", 0.1, 40.0, 7.0),
                (
                    "rising",
                    "https://x.test/b",
                    1.0,
                    if current { 30.0 } else { 10.0 },
                    6.0,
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

        let uri = format!("/api/sites/{site_id}/reports/seo-opportunities?from={from}&to={to}");
        let (status, body) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["previousFrom"],
            (from - Duration::days(28)).to_string()
        );
        assert_eq!(body["previousTo"], (from - Duration::days(1)).to_string());
        let google = &body["sources"][0];
        assert_eq!(google["source"], "google");
        assert_eq!(google["comparable"], true);
        assert_eq!(google["coverage"]["current"]["coveredDays"], 28);
        assert_eq!(google["quickWins"][0]["query"], "striking distance");
        assert_eq!(google["risingQueries"][0]["query"], "rising");
        let bing = &body["sources"][1];
        assert_eq!(bing["source"], "bing");
        assert_eq!(bing["connected"], false);
        assert_eq!(bing["checks"]["quickWins"]["reason"], "notConnected");
        sqlx::query("INSERT INTO bing_webmaster_integrations(site_id,site_url,api_key_encrypted,connected_by) VALUES ($1,'https://x.test/',$2,$3)")
            .bind(site_id).bind(random_secret()).bind(connected_by).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions,position,ranked_impressions)
            SELECT $1, $2::date - n, 'total','',1,200,NULL,0 FROM generate_series(0,55) n")
            .bind(site_id).bind(to).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO bing_webmaster_metrics(site_id,metric_date,kind,value,clicks,impressions,position,ranked_impressions) VALUES
            ($1,$2,'query','bing only',1,200,5,200), ($1,$2,'page','https://x.test/live',1,200,5,200),
            ($1,$3,'page','https://x.test/gone?token=private#fragment',1,200,5,200),
            ($1,$3,'page','javascript:alert(1)',1,200,5,200)")
            .bind(site_id).bind(from).bind(from - Duration::days(7)).execute(&pool).await.unwrap();
        let (_, data) = send(&router, request("GET", &uri, Some(&owner), Value::Null)).await;
        let bing = &data["sources"][1];
        assert_eq!(bing["quickWins"][0]["query"], "bing only");
        assert_eq!(bing["inactivePages"][0]["page"], "https://x.test/gone");
        assert_eq!(bing["inactivePages"].as_array().unwrap().len(), 1);

        let (status, _) = send(&router, request("GET", &uri, Some(&stranger), Value::Null)).await;
        assert!(
            matches!(status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN),
            "{status}"
        );
        let (status, _) = send(&router, request("GET", &uri, None, Value::Null)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let too_long = format!(
            "/api/sites/{site_id}/reports/seo-opportunities?from={}&to={to}",
            to - Duration::days(400)
        );
        let (status, _) = send(
            &router,
            request("GET", &too_long, Some(&owner), Value::Null),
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
