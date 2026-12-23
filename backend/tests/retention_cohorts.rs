//! Privacy-preserving return cohorts (issue #162): known fixtures for entry, return, eligibility
//! and incomplete windows, plus retention, deletion, consent signals and permissions. Fixtures
//! are synthetic; every credential is generated per run.
//! Database tests require TEST_DATABASE_URL pointing to a disposable PostgreSQL database.
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{
    app,
    retention_cohorts::{
        cell, day_start, day_status, long_term, DayStatus, INACTIVITY_MINUTES, INTERVALS,
        MIN_ELIGIBLE,
    },
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn at(value: &str) -> DateTime<Utc> {
    value.parse().unwrap()
}

#[test]
fn intervals_are_contiguous_and_fit_inside_one_identity_lifetime() {
    assert_eq!(INTERVALS[0].start_minutes, INACTIVITY_MINUTES);
    for pair in INTERVALS.windows(2) {
        assert_eq!(pair[0].end_minutes, pair[1].start_minutes);
    }
    assert!(INTERVALS.iter().all(|i| i.end_minutes < 24 * 60));
}

#[test]
fn a_day_is_complete_only_once_its_utc_day_has_ended() {
    let day: NaiveDate = "2026-12-10".parse().unwrap();
    let cutoff = at("2026-01-01T00:00:00Z");
    let status = |now: &str| day_status(day, at(now), cutoff);
    assert_eq!(status("2026-12-09T12:00:00Z"), DayStatus::Incomplete);
    assert_eq!(status("2026-12-10T23:59:59Z"), DayStatus::Incomplete);
    assert_eq!(status("2026-12-11T00:00:00Z"), DayStatus::Complete);
}

#[test]
fn a_partly_expired_day_is_unavailable() {
    // Losing the first event of a day would turn a return into an entry.
    let day: NaiveDate = "2026-12-10".parse().unwrap();
    let now = at("2026-12-20T00:00:00Z");
    assert_eq!(
        day_status(day, now, at("2026-12-10T00:00:00Z")),
        DayStatus::Complete
    );
    assert_eq!(
        day_status(day, now, at("2026-12-10T00:00:01Z")),
        DayStatus::Expired
    );
    // Even a day still in progress cannot recover what was already removed.
    assert_eq!(
        day_status(day, at("2026-12-10T12:00:00Z"), at("2026-12-10T06:00:00Z")),
        DayStatus::Expired
    );
}

#[test]
fn cells_withhold_rates_that_are_small_incomplete_or_expired() {
    let interval = &INTERVALS[0];
    assert_eq!(
        cell(interval, DayStatus::Complete, 40, 10),
        json!({"key":"30m-2h","status":"available","eligible":40,"returned":10,"rate":0.25})
    );
    assert_eq!(
        cell(interval, DayStatus::Complete, MIN_ELIGIBLE - 1, 3),
        json!({"key":"30m-2h","status":"insufficient","eligible":MIN_ELIGIBLE - 1,"returned":null,"rate":null})
    );
    for (status, name) in [
        (DayStatus::Incomplete, "incomplete"),
        (DayStatus::Expired, "unavailable"),
    ] {
        assert_eq!(
            cell(interval, status, 40, 10),
            json!({"key":"30m-2h","status":name,"eligible":null,"returned":null,"rate":null})
        );
    }
}

#[test]
fn retention_across_days_is_always_unavailable() {
    let rows = long_term();
    let mut keys = Vec::new();
    for row in rows.as_array().unwrap() {
        assert_eq!(row["status"], "unavailable");
        assert_eq!(row["reason"], "identifier-rotation");
        keys.push(row["key"].as_str().unwrap());
    }
    assert_eq!(keys, ["next-day", "next-week", "next-month"]);
}

#[test]
fn report_requires_analytics_not_sites_scope() {
    use slimlytics_backend::agent::{required_scope, ANALYTICS_READ};
    let path = format!("/api/sites/{}/retention-cohorts", Uuid::new_v4());
    assert_eq!(required_scope("GET", &path), ANALYTICS_READ);
}

// ---------------------------------------------------------------------------------------------
// Database-backed tests

const DESKTOP: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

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
        "203.0.113.62:443".parse::<std::net::SocketAddr>().unwrap(),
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

/// A new site in a zone far from UTC, to prove cohorts follow the identifier's UTC day.
async fn create_site(router: &Router, owner: &str) -> Uuid {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, created) = call(
        router,
        "POST",
        "/api/sites",
        Some(owner),
        Some(json!({"name":domain,"domain":domain,"timezone":"America/Los_Angeles"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["id"].as_str().unwrap().parse().unwrap()
}

struct Fixture<'a> {
    pool: &'a PgPool,
    site: Uuid,
    day: NaiveDate,
}

impl Fixture<'_> {
    /// `event` rows by one visitor at the given minutes after UTC midnight.
    async fn visit(&self, visitor: &str, event: &str, minutes: &[i64]) {
        for minute in minutes {
            sqlx::query(
                "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path)
                 VALUES($1,$2,$3,$3,$4,'https://cohort.test/','/')",
            )
            .bind(self.site)
            .bind(day_start(self.day) + Duration::minutes(*minute))
            .bind(visitor)
            .bind(event)
            .execute(self.pool)
            .await
            .unwrap();
        }
    }

    /// `count` distinct visitors who each view a page at the given minutes.
    async fn visitors(&self, count: i64, minutes: &[i64]) {
        for _ in 0..count {
            self.visit(&Uuid::new_v4().to_string(), "pageview", minutes)
                .await;
        }
    }
}

async fn run(pool: &PgPool, sql: &'static str, site: Uuid) {
    sqlx::query(sql).bind(site).execute(pool).await.unwrap();
}

async fn keep_days(pool: &PgPool, site: Uuid, days: i32) {
    sqlx::query("UPDATE sites SET retention_days=$2 WHERE id=$1")
        .bind(site)
        .bind(days)
        .execute(pool)
        .await
        .unwrap();
}

fn uri(site: Uuid, from: NaiveDate, to: NaiveDate) -> String {
    format!("/api/sites/{site}/retention-cohorts?from={from}&to={to}")
}

async fn report(router: &Router, token: &str, uri: &str) -> Value {
    let (status, body) = call(router, "GET", uri, Some(token), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

type Cell = (String, Option<i64>, Option<i64>);

/// (status, eligible, returned) of each interval, in order.
fn cells(list: &Value) -> Vec<Cell> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["status"].as_str().unwrap().to_owned(),
                c["eligible"].as_i64(),
                c["returned"].as_i64(),
            )
        })
        .collect()
}

fn available(eligible: i64, returned: i64) -> Cell {
    ("available".into(), Some(eligible), Some(returned))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn known_cohort_counts_entries_returns_and_eligible_visitors() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let day = Utc::now().date_naive() - Duration::days(3);
    let f = Fixture {
        pool: &pool,
        site,
        day,
    };
    let h = 60;
    // Entered at 08:00: every window ends by 20:00, so all are eligible everywhere.
    f.visitors(12, &[8 * h]).await; // never return
    f.visitors(4, &[8 * h, 9 * h]).await; // 30m-2h
    f.visitors(3, &[8 * h, 11 * h]).await; // 2h-6h
    f.visitors(2, &[8 * h, 9 * h, 15 * h]).await; // 30m-2h and 6h-12h

    // Boundaries: a window includes its start and excludes its end.
    f.visitors(1, &[8 * h, 8 * h + 30]).await; // exactly 30m: 30m-2h
    f.visitors(1, &[8 * h, 10 * h]).await; // exactly 2h: 2h-6h
    f.visitors(1, &[8 * h, 20 * h]).await; // exactly 12h: outside every window

    // Continuous browsing for two hours is one visit, not a return.
    f.visitors(1, &[480, 505, 530, 555, 580, 605]).await;
    // A custom event keeps a visit alive and is not itself a return.
    let active = Uuid::new_v4().to_string();
    f.visit(&active, "pageview", &[480, 530]).await;
    f.visit(&active, "signup", &[505, 700]).await;
    // Custom events alone never enter a cohort.
    f.visit(&Uuid::new_v4().to_string(), "signup", &[480, 600])
        .await;
    // Entered at 21:00: only the 30m-2h window fits before the identifier rotates. The return
    // at 23:30 is real but falls in a window that could not be fully observed.
    f.visitors(5, &[21 * h, 23 * h + 30]).await;
    f.visitors(1, &[22 * h]).await; // window ends exactly at midnight: eligible
    f.visitors(1, &[22 * h + 1]).await; // one minute later: not eligible

    let body = report(&router, &owner, &uri(site, day, day)).await;
    assert_eq!(body["timezone"], "UTC");
    assert_eq!(body["minEligible"], MIN_ELIGIBLE);
    assert_eq!(body["cohorts"].as_array().unwrap().len(), 1);
    let cohort = &body["cohorts"][0];
    assert_eq!(cohort["date"], day.to_string());
    assert_eq!(cohort["status"], "complete");
    // 26 at 08:00 plus 7 in the evening.
    assert_eq!(cohort["visitors"], 33);
    let expected = vec![available(32, 7), available(26, 4), available(26, 2)];
    assert_eq!(cells(&cohort["intervals"]), expected);
    assert_eq!(cohort["intervals"][0]["rate"], 0.2188);
    assert_eq!(cells(&body["summary"]), expected);
    assert_eq!(body["longTerm"], long_term());
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn cohorts_never_join_days_and_small_days_pool_into_the_summary() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let today = Utc::now().date_naive();
    let first = today - Duration::days(4);
    let on = |day| Fixture {
        pool: &pool,
        site,
        day,
    };
    for _ in 0..12 {
        // The same stored ID on two days must still be two unrelated entries.
        let id = Uuid::new_v4().to_string();
        on(first).visit(&id, "pageview", &[60, 120]).await;
        on(first + Duration::days(1))
            .visit(&id, "pageview", &[60, 120])
            .await;
    }
    // An unfinished day is shown as such and never pooled.
    on(today).visitors(30, &[0]).await;

    let body = report(&router, &owner, &uri(site, first, today)).await;
    let cohorts = body["cohorts"].as_array().unwrap();
    assert_eq!(cohorts.len(), 5);
    for cohort in &cohorts[..2] {
        assert_eq!(cohort["visitors"], 12);
        assert_eq!(
            cells(&cohort["intervals"])[0],
            ("insufficient".into(), Some(12), None)
        );
    }
    assert_eq!(cells(&body["summary"])[0], available(24, 24));
    assert_eq!(cells(&body["summary"])[1], available(24, 0));
    let current = &cohorts[4];
    assert_eq!(current["status"], "incomplete");
    assert_eq!(current["visitors"], 30);
    assert!(cells(&current["intervals"])
        .iter()
        .all(|c| *c == ("incomplete".into(), None, None)));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn excluded_traffic_deletion_and_retention_are_respected() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let day = Utc::now().date_naive() - Duration::days(3);
    let f = Fixture {
        pool: &pool,
        site,
        day,
    };
    // Each update marks every event of one visitor as traffic the report must leave out.
    for sql in [
        "UPDATE events SET privacy_mode='gpc' WHERE site_id=$1 AND visitor_id='gpc'",
        "UPDATE events SET traffic_class='bot' WHERE site_id=$1 AND visitor_id='bot'",
        "UPDATE events SET traffic_class='internal' WHERE site_id=$1 AND visitor_id='internal'",
        "UPDATE events SET ingestion_source='server' WHERE site_id=$1 AND visitor_id='server'",
        "UPDATE events SET path='/private/area' WHERE site_id=$1 AND visitor_id='private'",
        // One GPC event is enough to leave the whole visitor-day out.
        "UPDATE events SET privacy_mode='gpc', path='/private/gpc' WHERE site_id=$1 AND visitor_id='mixed'
           AND occurred_at=(SELECT max(occurred_at) FROM events WHERE site_id=$1)",
    ] {
        let visitor = sql.split("visitor_id='").nth(1).unwrap();
        let visitor = visitor.split('\'').next().unwrap();
        f.visit(visitor, "pageview", &[60, 120]).await;
        run(&pool, sql, site).await;
    }
    run(
        &pool,
        "UPDATE sites SET excluded_paths=ARRAY['/private/*'] WHERE id=$1",
        site,
    )
    .await;
    f.visitors(MIN_ELIGIBLE, &[60]).await;
    f.visit("returning", "pageview", &[60, 120]).await;

    let link = uri(site, day, day);
    let body = report(&router, &owner, &link).await;
    assert_eq!(body["cohorts"][0]["visitors"], MIN_ELIGIBLE + 1);
    assert_eq!(cells(&body["summary"])[0], available(MIN_ELIGIBLE + 1, 1));

    // Deleting a visitor's events removes them from numerator and denominator at once.
    run(
        &pool,
        "DELETE FROM events WHERE site_id=$1 AND visitor_id='returning'",
        site,
    )
    .await;
    let body = report(&router, &owner, &link).await;
    assert_eq!(cells(&body["summary"])[0], available(MIN_ELIGIBLE, 0));

    // Beyond retention nothing is reported, even while expired rows await pruning.
    keep_days(&pool, site, 2).await;
    let expired = report(&router, &owner, &link).await;
    let cohort = &expired["cohorts"][0];
    assert_eq!(cohort["status"], "unavailable");
    assert_eq!(cohort["reason"], "retention");
    assert_eq!(cohort["visitors"], Value::Null);
    let withheld: Cell = ("unavailable".into(), None, None);
    assert_eq!(cells(&cohort["intervals"])[0], withheld);
    assert_eq!(cells(&expired["summary"])[0], withheld);

    // Raising retention later cannot bring the lost history back.
    keep_days(&pool, site, 365).await;
    let raised = report(&router, &owner, &link).await;
    assert_eq!(raised["cohorts"][0]["status"], "unavailable");
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn collected_visits_stay_unlinkable_across_utc_midnight() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let (key, domain): (Uuid, String) = sqlx::query_as(
        "UPDATE sites SET allowed_origins=ARRAY['https://'||domain] WHERE id=$1
         RETURNING write_key,domain",
    )
    .bind(site)
    .fetch_one(&pool)
    .await
    .unwrap();
    let today = Utc::now().date_naive();
    let midnight = day_start(today);
    // The same browser and address, a minute before UTC midnight and right at it.
    for moment in [midnight - Duration::minutes(1), midnight] {
        let event = json!({"name":"pageview","url":format!("https://{domain}/"),
                           "occurredAt":moment});
        let request = Request::post(format!("/api/collect/{key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, format!("https://{domain}"))
            .header(header::USER_AGENT, DESKTOP)
            .body(Body::from(event.to_string()))
            .unwrap();
        let (status, body) = send(&router, request).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    }
    let stored: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT visitor_id FROM events WHERE site_id=$1")
            .bind(site)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(stored.len(), 2);
    let link = uri(site, today - Duration::days(1), today);
    let body = report(&router, &owner, &link).await;
    assert_eq!(body["cohorts"][0]["visitors"], 1);
    assert_eq!(body["cohorts"][1]["visitors"], 1);
    // The report is aggregate: no identifier leaves the server.
    let text = body.to_string();
    assert!(stored.iter().all(|id| !text.contains(id.as_str())));
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn report_is_members_only_and_validates_its_range() {
    let (pool, router) = setup().await;
    let owner = register(&router).await;
    let site = create_site(&router, &owner).await;
    let today = Utc::now().date_naive();
    let link = uri(site, today - Duration::days(6), today);

    let empty = report(&router, &owner, &link).await;
    assert_eq!(empty["cohorts"].as_array().unwrap().len(), 7);
    let none: Cell = ("insufficient".into(), Some(0), None);
    assert_eq!(cells(&empty["summary"])[0], none);

    let (status, _) = call(&router, "GET", &link, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let stranger = register(&router).await;
    let (status, _) = call(&router, "GET", &link, Some(&stranger), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for bad in [
        uri(site, today, today - Duration::days(1)),
        uri(site, today - Duration::days(400), today),
    ] {
        let (status, _) = call(&router, "GET", &bad, Some(&owner), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // Viewers can read it once they are members.
    let (_, me) = call(&router, "GET", "/api/auth/me", Some(&stranger), None).await;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2::uuid,'viewer')")
        .bind(site)
        .bind(me["id"].as_str().or(me["user"]["id"].as_str()).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    report(&router, &stranger, &link).await;
}
