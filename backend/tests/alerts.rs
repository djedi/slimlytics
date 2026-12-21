use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{
    alerts::{deliver_due, evaluate_alerts, Sender, MAX_ATTEMPTS},
    app, AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tower::ServiceExt;
use uuid::Uuid;

/// Records webhook deliveries instead of sending them; fails while `fail` is set.
#[derive(Default)]
struct FakeSender {
    fail: AtomicBool,
    sent: Mutex<Vec<(String, Value, String)>>,
}

impl Sender for FakeSender {
    async fn send(&self, url: &str, payload: &Value, secret: &str) -> Result<(), String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("webhook returned HTTP 503".into());
        }
        self.sent
            .lock()
            .unwrap()
            .push((url.to_owned(), payload.clone(), secret.to_owned()));
        Ok(())
    }
}

/// Rules are opt-in and per user; evaluation fires once per episode, honours cooldowns, sends
/// recoveries, skips unavailable signals; the queue retries with backoff, gives up, can be
/// retried by its owner, and never crosses tenants.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn alert_rules_fire_recover_and_deliver_durably() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let identity = random_secret().into_bytes();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        identity.clone(),
    ));
    let (alice, alice_id) = register(&router).await;
    let (bob, _) = register(&router).await;
    let (carol, carol_id) = register(&router).await;
    let site = create_site(&router, &alice).await;
    let foreign = create_site(&router, &bob).await;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2,'viewer')")
        .bind(&site)
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();

    // Every kind is listed, and every one starts disabled.
    let (status, body) = call(
        &router,
        "GET",
        &format!("/api/sites/{site}/alerts"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rules = body["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 12, "{body}");
    assert!(rules.iter().all(|r| r["enabled"] == false), "{body}");
    for kind in [
        "trafficSpike",
        "trafficDrop",
        "staleTracking",
        "firstVisitor",
        "firstConversion",
        "revenueMilestone",
        "botSpike",
        "rankingDrop",
        "googleAuthFailure",
        "bingAuthFailure",
        "newReferrer",
        "notFoundSpike",
    ] {
        assert!(rules.iter().any(|r| r["kind"] == kind), "{kind}: {body}");
    }

    // Tenant isolation and permissions.
    let path = |kind: &str| format!("/api/sites/{site}/alerts/{kind}");
    let (status, _) = call(
        &router,
        "GET",
        &format!("/api/sites/{site}/alerts"),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &router,
        "PUT",
        &path("trafficDrop"),
        &bob,
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let webhook = json!({"enabled": true, "channel": "webhook", "webhookUrl": "https://alerts.example.test/hook"});
    let (status, _) = call(&router, "PUT", &path("firstVisitor"), &carol, Some(webhook)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "viewers may only use in-app alerts"
    );
    let (status, body) = call(
        &router,
        "PUT",
        &path("firstVisitor"),
        &carol,
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Validation.
    for bad in [
        json!({"enabled": true, "threshold": -1}),
        json!({"enabled": true, "cooldownMinutes": 999999}),
        json!({"enabled": true, "channel": "webhook", "webhookUrl": "http://localhost/hook"}),
        json!({"enabled": true, "channel": "webhook"}),
        json!({"enabled": true, "channel": "sms"}),
    ] {
        let (status, body) = call(
            &router,
            "PUT",
            &path("trafficDrop"),
            &alice,
            Some(bad.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    let (status, _) = call(
        &router,
        "PUT",
        &path("weather"),
        &alice,
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Alice opts in.
    for (kind, input) in [
        (
            "trafficDrop",
            json!({"enabled": true, "threshold": 50, "cooldownMinutes": 60}),
        ),
        ("staleTracking", json!({"enabled": true, "threshold": 24})),
        ("firstVisitor", json!({"enabled": true})),
        ("rankingDrop", json!({"enabled": true})),
        ("googleAuthFailure", json!({"enabled": true})),
    ] {
        let (status, body) = call(&router, "PUT", &path(kind), &alice, Some(input)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!(body["enabled"], true);
    }
    let (status, body) = call(
        &router,
        "PUT",
        &path("revenueMilestone"),
        &alice,
        Some(
            json!({"enabled": true, "threshold": 100, "channel": "webhook",
                    "webhookUrl": "https://alerts.example.test/hook"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let revenue_secret = body["signingSecret"]
        .as_str()
        .expect("webhook secret")
        .to_owned();
    // A disabled rule never fires.
    call(
        &router,
        "PUT",
        &path("botSpike"),
        &alice,
        Some(json!({"enabled": false})),
    )
    .await;
    // Bob's site has traffic and a rule, but Alice must never see its notifications.
    let (status, _) = call(
        &router,
        "PUT",
        &format!("/api/sites/{foreign}/alerts/firstVisitor"),
        &bob,
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let now = Utc::now();
    // 100 human page views a day for the previous week, then 10 in the last day.
    for day in 1..=7 {
        for _ in 0..100 {
            pageview(
                &pool,
                &site,
                now - Duration::days(day) - Duration::hours(1),
                None,
            )
            .await;
        }
    }
    for _ in 0..10 {
        pageview(&pool, &site, now - Duration::hours(2), None).await;
    }
    pageview(&pool, &foreign, now - Duration::hours(2), None).await;
    revenue(&pool, &site, now - Duration::hours(3), "150").await;
    set_last_accepted(&pool, &site, now - Duration::hours(30)).await;

    let summary = evaluate_alerts(&pool, now).await.unwrap();
    assert!(summary.triggered >= 5, "{summary:?}");
    let kinds = notification_kinds(&router, &alice).await;
    for kind in [
        "trafficDrop",
        "staleTracking",
        "firstVisitor",
        "revenueMilestone",
    ] {
        assert!(
            kinds.contains(&(kind.to_owned(), "triggered".to_owned())),
            "{kind}: {kinds:?}"
        );
    }
    assert!(!kinds.iter().any(|(k, _)| k == "botSpike"), "{kinds:?}");
    assert!(
        !kinds.iter().any(|(k, _)| k == "rankingDrop"),
        "no Search Console data: {kinds:?}"
    );
    let carol_kinds = notification_kinds(&router, &carol).await;
    assert_eq!(
        carol_kinds,
        vec![("firstVisitor".to_owned(), "triggered".to_owned())]
    );
    let (_, body) = call(&router, "GET", "/api/account/notifications", &bob, None).await;
    assert!(
        body["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["siteId"] == foreign.as_str()),
        "{body}"
    );

    // Unavailable signals are reported on the rule, not as alerts.
    let (_, body) = call(
        &router,
        "GET",
        &format!("/api/sites/{site}/alerts"),
        &alice,
        None,
    )
    .await;
    let rule = |kind: &str| {
        body["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == kind)
            .unwrap()
            .clone()
    };
    assert_eq!(
        rule("rankingDrop")["state"]["availability"],
        "unavailable",
        "{body}"
    );
    assert_eq!(rule("trafficDrop")["state"]["status"], "firing", "{body}");

    // Re-running an evaluation never duplicates.
    let before = notification_count(&pool, alice_id).await;
    evaluate_alerts(&pool, now).await.unwrap();
    evaluate_alerts(&pool, now + Duration::minutes(1))
        .await
        .unwrap();
    assert_eq!(notification_count(&pool, alice_id).await, before);

    // An expired Google authorization fires once connected.
    sqlx::query(
        "INSERT INTO search_console_integrations(site_id,refresh_token_encrypted,connected_by,last_error)
         VALUES($1::uuid,'x',$2,'Google authorization expired or was revoked (invalid_grant)')",
    )
    .bind(&site)
    .bind(alice_id)
    .execute(&pool)
    .await
    .unwrap();
    evaluate_alerts(&pool, now + Duration::minutes(2))
        .await
        .unwrap();
    let kinds = notification_kinds(&router, &alice).await;
    assert!(
        kinds.contains(&("googleAuthFailure".to_owned(), "triggered".to_owned())),
        "{kinds:?}"
    );

    let (_, inbox) = call(&router, "GET", "/api/account/notifications", &alice, None).await;
    assert!(!inbox.to_string().contains("invalid_grant"));
    // Traffic and tracking recover; one-shot alerts do not "recover".
    for _ in 0..100 {
        pageview(&pool, &site, now - Duration::hours(1), None).await;
    }
    set_last_accepted(&pool, &site, now).await;
    evaluate_alerts(&pool, now + Duration::minutes(3))
        .await
        .unwrap();
    let kinds = notification_kinds(&router, &alice).await;
    assert!(
        kinds.contains(&("trafficDrop".to_owned(), "recovered".to_owned())),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("staleTracking".to_owned(), "recovered".to_owned())),
        "{kinds:?}"
    );
    assert!(
        !kinds.contains(&("firstVisitor".to_owned(), "recovered".to_owned())),
        "{kinds:?}"
    );

    // A relapse inside the 60 minute cooldown is suppressed; after it, it fires again.
    sqlx::query("DELETE FROM events WHERE site_id=$1::uuid AND occurred_at > $2")
        .bind(&site)
        .bind(now - Duration::hours(12))
        .execute(&pool)
        .await
        .unwrap();
    let drops = |kinds: &[(String, String)]| {
        kinds
            .iter()
            .filter(|k| k.0 == "trafficDrop" && k.1 == "triggered")
            .count()
    };
    evaluate_alerts(&pool, now + Duration::minutes(10))
        .await
        .unwrap();
    assert_eq!(drops(&notification_kinds(&router, &alice).await), 1);
    evaluate_alerts(&pool, now + Duration::minutes(90))
        .await
        .unwrap();
    assert_eq!(drops(&notification_kinds(&router, &alice).await), 2);

    // Delivery: in-app delivers immediately; a failing webhook retries with backoff.
    let sender = FakeSender::default();
    sender.fail.store(true, Ordering::SeqCst);
    let at = now + Duration::minutes(91);
    let result = deliver_due(&pool, &identity, &sender, at).await.unwrap();
    assert!(result.delivered >= 5, "{result:?}");
    assert_eq!(result.retried, 1, "{result:?}");
    let (attempts, status, next): (i32, String, DateTime<Utc>) = sqlx::query_as(
        "SELECT attempts,status,next_attempt_at FROM alert_notifications WHERE kind='revenueMilestone'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((attempts, status.as_str()), (1, "pending"));
    assert!(next > at, "backoff schedules the retry later");
    let again = deliver_due(&pool, &identity, &sender, at).await.unwrap();
    assert_eq!(again.retried + again.failed, 0, "not due yet: {again:?}");
    let mut clock = at;
    for _ in 1..MAX_ATTEMPTS {
        clock += Duration::days(1);
        deliver_due(&pool, &identity, &sender, clock).await.unwrap();
    }
    let (attempts, status): (i32, String) = sqlx::query_as(
        "SELECT attempts,status FROM alert_notifications WHERE kind='revenueMilestone'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((attempts, status.as_str()), (MAX_ATTEMPTS, "failed"));

    // Only the owner may retry; then delivery succeeds with a signed, privacy-safe payload.
    let id: Uuid =
        sqlx::query_scalar("SELECT id FROM alert_notifications WHERE kind='revenueMilestone'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, _) = call(
        &router,
        "POST",
        &format!("/api/account/notifications/{id}/retry"),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        &router,
        "POST",
        &format!("/api/account/notifications/{id}/retry"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "pending");
    sender.fail.store(false, Ordering::SeqCst);
    deliver_due(&pool, &identity, &sender, Utc::now() + Duration::days(30))
        .await
        .unwrap();
    let sent = sender.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (url, payload, secret) = &sent[0];
    assert_eq!(url, "https://alerts.example.test/hook");
    assert_eq!(secret, &revenue_secret);
    assert_eq!(payload["kind"], "revenueMilestone");
    assert_eq!(payload["transition"], "triggered");
    let text = payload.to_string();
    assert!(
        !text.contains("@example.test"),
        "no email in payloads: {text}"
    );
    assert!(
        !text.contains("visitor"),
        "no visitor identifiers in payloads: {text}"
    );

    // Marking read is per owner.
    let (status, _) = call(
        &router,
        "POST",
        &format!("/api/account/notifications/{id}/read"),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        &router,
        "POST",
        &format!("/api/account/notifications/{id}/read"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["readAt"].is_string());

    // A downgrade must invalidate webhook delivery even for already claimed work.
    sqlx::query("UPDATE site_memberships SET role='viewer' WHERE site_id=$1::uuid AND user_id=$2")
        .bind(&site)
        .bind(alice_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE alert_notifications SET status='delivering', locked_until=now() WHERE id=$1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    deliver_due(&pool, &identity, &sender, Utc::now() + Duration::days(31))
        .await
        .unwrap();
    assert_eq!(sender.sent.lock().unwrap().len(), 1);
    // Losing access removes the rule and cancels anything still queued for that user.
    sqlx::query("DELETE FROM site_memberships WHERE site_id=$1::uuid AND user_id=$2")
        .bind(&site)
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(notification_kinds(&router, &carol).await.is_empty());
    let rules: i64 = sqlx::query_scalar("SELECT count(*) FROM alert_rules WHERE user_id=$1")
        .bind(carol_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rules, 0);

    let ref_path = path("newReferrer");
    let (status, _) = call(
        &router,
        "PUT",
        &ref_path,
        &alice,
        Some(json!({"enabled":true,"threshold":1,"cooldownMinutes":0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for host in ["a.test", "a.test", "b.test"] {
        pageview(&pool, &site, now, Some(host)).await;
    }
    let at = now + Duration::hours(2);
    let count = || async {
        notification_kinds(&router, &alice)
            .await
            .iter()
            .filter(|k| k.0 == "newReferrer")
            .count()
    };
    evaluate_alerts(&pool, at).await.unwrap();
    assert_eq!(count().await, 0, "short tracking history");
    pageview(&pool, &site, now - Duration::days(32), None).await;
    pageview(&pool, &site, now - Duration::days(12), Some("b.test")).await;
    sqlx::query("UPDATE events SET traffic_class='bot' WHERE site_id=$1::uuid AND referrer_host='b.test' AND occurred_at<$2")
        .bind(&site).bind(now - Duration::days(10)).execute(&pool).await.unwrap();
    for (minute, days, expected) in [
        (1, 7, 0),
        (2, 90, 0),
        (3, 90, 1),
        (2, 90, 1),
        (4, 90, 2),
        (5, 90, 2),
    ] {
        if minute == 3 {
            // Simulate a site with uninterrupted retained history.
            sqlx::query("UPDATE sites SET tracking_history_start=$2 WHERE id=$1::uuid")
                .bind(&site)
                .bind(now - Duration::days(32))
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE sites SET retention_days=$2 WHERE id=$1::uuid")
            .bind(&site)
            .bind(days)
            .execute(&pool)
            .await
            .unwrap();
        evaluate_alerts(&pool, at + Duration::minutes(minute))
            .await
            .unwrap();
        assert_eq!(count().await, expected, "minute {minute}, retention {days}");
    }

    // A pending one-shot follows the destination without changing its dedupe identity.

    let visitor = format!("/api/sites/{foreign}/alerts/firstVisitor");
    let (_, saved) = call(
        &router,
        "PUT",
        &visitor,
        &bob,
        Some(json!({"channel":"webhook","webhookUrl":"https://alerts.example.test/new"})),
    )
    .await;
    assert_eq!(saved["channel"], "webhook");
    let (_, inbox) = call(&router, "GET", "/api/account/notifications", &bob, None).await;
    assert_eq!(inbox["notifications"][0]["status"], "delivered");

    let milestone = format!("/api/sites/{foreign}/alerts/revenueMilestone");
    revenue(&pool, &foreign, now - Duration::days(100), "500").await;
    revenue(&pool, &foreign, now, "120").await;
    sqlx::query("UPDATE sites SET retention_days=7 WHERE id=$1::uuid")
        .bind(&foreign)
        .execute(&pool)
        .await
        .unwrap();
    call(
        &router,
        "PUT",
        &milestone,
        &bob,
        Some(json!({"enabled":true,"threshold":100})),
    )
    .await;
    call(
        &router,
        "PUT",
        &path("notFoundSpike"),
        &alice,
        Some(json!({"enabled":true})),
    )
    .await;
    sqlx::query("INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path) SELECT $1::uuid,$2,'v','s','404','https://example.test/','/' FROM generate_series(1,12)").bind(&site).bind(now).execute(&pool).await.unwrap();
    evaluate_alerts(&pool, now + Duration::hours(3))
        .await
        .unwrap();
    call(
        &router,
        "PUT",
        &milestone,
        &bob,
        Some(json!({"channel":"webhook","webhookUrl":"https://alerts.example.test/new"})),
    )
    .await;
    evaluate_alerts(&pool, now + Duration::days(9))
        .await
        .unwrap();
    let (_, inbox) = call(&router, "GET", "/api/account/notifications", &bob, None).await;
    let n = &inbox["notifications"][0];
    let recovered = notification_kinds(&router, &alice)
        .await
        .contains(&("notFoundSpike".into(), "recovered".into()));
    assert_eq!(
        json!([n["channel"], n["status"], n["payload"]["value"], recovered]),
        json!(["webhook", "pending", 120.0, true])
    );
    // Toggle a pending milestone and a delivered one without changing destinations.
    for enabled in [false, true] {
        for route in [&milestone, &visitor] {
            let (status, _) = call(
                &router,
                "PUT",
                route,
                &bob,
                Some(json!({"enabled":enabled})),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
        let (_, current) = call(&router, "GET", "/api/account/notifications", &bob, None).await;
        assert_eq!(current["notifications"][0]["id"], n["id"]);
        assert_eq!(current["notifications"][1]["status"], "delivered");
        if !enabled {
            assert_eq!(current["notifications"][0]["status"], "cancelled");
        }
    }
    let stale = format!("/api/sites/{foreign}/alerts/staleTracking");
    set_last_accepted(&pool, &foreign, now).await;
    call(&router, "PUT", &stale, &bob, Some(json!({"enabled":true}))).await;
    evaluate_alerts(&pool, now + Duration::days(10))
        .await
        .unwrap();
    call(
        &router,
        "PUT",
        &stale,
        &bob,
        Some(json!({"channel":"webhook","webhookUrl":"https://alerts.example.test/fixed"})),
    )
    .await;
    evaluate_alerts(&pool, now + Duration::days(11))
        .await
        .unwrap();
    let (_, current) = call(&router, "GET", "/api/account/notifications", &bob, None).await;
    let rows = current["notifications"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        json!([rows[0]["channel"], rows[0]["status"], rows[1]["status"]]),
        json!(["webhook", "pending", "pending"])
    );

    // A recovery must not overtake its trigger during backoff.
    sender.fail.store(true, Ordering::SeqCst);
    let tick = now + Duration::days(12);
    deliver_due(&pool, &identity, &sender, tick).await.unwrap();
    set_last_accepted(&pool, &foreign, tick).await;
    evaluate_alerts(&pool, tick + Duration::seconds(5))
        .await
        .unwrap();
    sender.fail.store(false, Ordering::SeqCst);
    deliver_due(&pool, &identity, &sender, tick + Duration::seconds(10))
        .await
        .unwrap();
    deliver_due(&pool, &identity, &sender, tick + Duration::minutes(2))
        .await
        .unwrap();
    let transitions = sender
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, p, _)| p["kind"] == "staleTracking")
        .map(|(_, p, _)| p["transition"].clone())
        .collect::<Vec<_>>();

    // Hold inserts until both partial PUTs have started against a missing rule.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE alert_rules IN SHARE MODE")
        .execute(&mut *gate)
        .await
        .unwrap();
    let route = format!("/api/sites/{foreign}/alerts/trafficSpike");
    let (a, b, _) = tokio::join!(
        call(&router, "PUT", &route, &bob, Some(json!({"enabled":true}))),
        call(&router, "PUT", &route, &bob, Some(json!({"threshold":75}))),
        async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            gate.commit().await.unwrap();
        }
    );
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK));
    let settings: (bool, f64) = sqlx::query_as(
        "SELECT enabled, threshold FROM alert_rules WHERE site_id=$1::uuid AND kind='trafficSpike'",
    )
    .bind(&foreign)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        json!([settings, transitions]),
        json!([[true, 75.0], ["triggered", "recovered"]])
    );

    // Four views per hour: 296 baseline views in 73 hours, not four days.
    let (owner, _) = register(&router).await;
    let steady = create_site(&router, &owner).await;
    let spike = format!("/api/sites/{steady}/alerts/trafficSpike");
    assert_eq!(
        call(
            &router,
            "PUT",
            &spike,
            &owner,
            Some(json!({"enabled":true,"threshold":25}))
        )
        .await
        .0,
        StatusCode::OK
    );
    for hour in 0..=97 {
        for _ in 0..4 {
            pageview(&pool, &steady, now - Duration::hours(hour), None).await;
        }
    }
    evaluate_alerts(&pool, now).await.unwrap();
    assert!(notification_kinds(&router, &owner).await.is_empty());
    for _ in 0..50 {
        pageview(&pool, &steady, now, None).await;
    }
    evaluate_alerts(&pool, now + Duration::minutes(1))
        .await
        .unwrap();
    assert_eq!(notification_kinds(&router, &owner).await.len(), 1);

    // Do not leave expired events or pending work for other worker tests.
    for fixture in [&foreign, &site, &steady] {
        sqlx::query("DELETE FROM sites WHERE id=$1::uuid")
            .bind(fixture)
            .execute(&pool)
            .await
            .unwrap();
    }
}

async fn notification_kinds(router: &Router, token: &str) -> Vec<(String, String)> {
    let (status, body) = call(router, "GET", "/api/account/notifications", token, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut kinds: Vec<(String, String)> = body["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n["kind"].as_str().unwrap().to_owned(),
                n["transition"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    kinds.sort();
    kinds
}

async fn notification_count(pool: &PgPool, user: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM alert_notifications WHERE user_id=$1")
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn pageview(pool: &PgPool, site: &str, at: DateTime<Utc>, referrer: Option<&str>) {
    let visitor = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer_host)
         VALUES($1::uuid,$2,$3,$3,'pageview','https://example.test/','/',$4)",
    )
    .bind(site)
    .bind(at)
    .bind(&visitor)
    .bind(referrer)
    .execute(pool)
    .await
    .unwrap();
}

async fn revenue(pool: &PgPool, site: &str, at: DateTime<Utc>, amount: &str) {
    let visitor = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,
           revenue_amount,revenue_currency)
         VALUES($1::uuid,$2,$3,$3,'purchase','https://example.test/','/',$4::numeric,'USD')",
    )
    .bind(site)
    .bind(at)
    .bind(&visitor)
    .bind(amount)
    .execute(pool)
    .await
    .unwrap();
}

async fn set_last_accepted(pool: &PgPool, site: &str, at: DateTime<Utc>) {
    sqlx::query(
        "INSERT INTO collection_health(site_id,accepted_total,last_accepted_at) VALUES($1::uuid,1,$2)
         ON CONFLICT (site_id) DO UPDATE SET last_accepted_at=$2",
    )
    .bind(site)
    .bind(at)
    .execute(pool)
    .await
    .unwrap();
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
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
    let id = me["id"]
        .as_str()
        .or(me["user"]["id"].as_str())
        .unwrap()
        .parse()
        .unwrap();
    (token, id)
}

async fn create_site(router: &Router, token: &str) -> String {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        token,
        Some(json!({"name": domain, "domain": domain, "timezone": "UTC",
                    "allowed_origins": [format!("https://{domain}")]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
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
