use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde_json::{json, Value};
use slimlytics_backend::{
    alerts::MAX_ATTEMPTS,
    app,
    app::{deliver_briefings, enqueue_briefings},
    briefings::{
        verify_unsubscribe_token, Mailer, OutgoingEmail, SmtpConfig, SmtpMailer, Summarizer,
    },
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tower::ServiceExt;
use uuid::Uuid;

#[derive(Default)]
struct FakeMailer {
    fail: AtomicBool,
    sent: Mutex<Vec<OutgoingEmail>>,
}

impl Mailer for FakeMailer {
    async fn send(&self, email: &OutgoingEmail) -> Result<(), String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("SMTP server replied 451".into());
        }
        self.sent.lock().unwrap().push(email.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeSummarizer {
    fail: AtomicBool,
    inputs: Mutex<Vec<Value>>,
}

impl Summarizer for FakeSummarizer {
    async fn summarize(&self, input: &Value) -> Result<String, String> {
        self.inputs.lock().unwrap().push(input.clone());
        if self.fail.load(Ordering::SeqCst) {
            return Err("AI service returned HTTP 500".into());
        }
        Ok("Site 1 had a record day.".into())
    }
}

/// Opt-in, timezone-aware scheduling; preview; the durable outbox delivers once per period,
/// retries and gives up; optional AI summaries see only aggregates; unsubscribe links work
/// without signing in and only for their own subscription; other users' data never appears.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn briefings_schedule_preview_deliver_retry_and_unsubscribe() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let (verification_port, verification_sink) = mail_sink().await;
    let identity = random_secret().into_bytes();
    let jwt = random_secret();
    let state = AppState::new(pool.clone(), jwt.clone(), identity.clone())
        .with_public_url("https://slimlytics.example.test")
        .unwrap()
        .with_briefing_features(
            Some(
                SmtpConfig::parse(
                    &format!("smtp://127.0.0.1:{verification_port}"),
                    "reports@example.test",
                )
                .unwrap(),
            ),
            true,
        );
    let router = app(state.clone());
    let (alice, alice_id, alice_email) = register(&router).await;
    let verify = "/api/account/briefings/verification";
    assert_eq!(
        call(
            &router,
            "PUT",
            "/api/account/briefings/daily",
            &alice,
            Some(json!({"enabled":true}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&router, "POST", verify, &alice, Some(json!({}))).await,
        (StatusCode::OK, json!({"verified":false}))
    );
    let wire = tokio::time::timeout(std::time::Duration::from_secs(3), verification_sink)
        .await
        .unwrap()
        .unwrap();
    assert!(!wire.contains("List-Unsubscribe"));
    use base64::Engine;
    let encoded = wire
        .split_once("\r\n\r\n")
        .unwrap()
        .1
        .split_once("\r\n.")
        .unwrap()
        .0
        .replace("\r\n", "");
    let text = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap(),
    )
    .unwrap();
    let code = text
        .split_whitespace()
        .find(|s| s.len() == 6 && s.bytes().all(|v| v.is_ascii_digit()))
        .unwrap();
    for status in [StatusCode::OK, StatusCode::BAD_REQUEST] {
        assert_eq!(
            call(&router, "POST", verify, &alice, Some(json!({"code":code})))
                .await
                .0,
            status
        );
    }
    let (bob, _, _) = register(&router).await;
    let (site, site_name) = create_site(&router, &alice).await;
    let (_, bob_site_name) = create_site(&router, &bob).await;
    // Seed relative to the subscriber's local day so "yesterday" is the record day.
    let today = Utc::now()
        .with_timezone(&chrono_tz::America::Denver)
        .date_naive();
    seed_history(&pool, &site, today).await;
    sqlx::query(
        "INSERT INTO seo_tasks(site_id,source,kind,dedupe_key,subject,recommended_action,
           potential_clicks,first_period_to,last_period_from,last_period_to)
         VALUES($1::uuid,'google','quickWin',$2,'/pricing-guide','Improve the title',37,$3,$3,$3)",
    )
    .bind(&site)
    .bind(Uuid::new_v4().to_string())
    .bind(today)
    .execute(&pool)
    .await
    .unwrap();

    // Concurrent first saves must merge independent fields, even without a row to lock.
    let path = "/api/account/briefings/weekly";
    let (first, second) = tokio::join!(
        call(&router, "PUT", path, &bob, Some(json!({"sendHour": 17}))),
        call(&router, "PUT", path, &bob, Some(json!({"weekday": 4}))),
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(second.0, StatusCode::OK);
    let (_, saved) = call(&router, "PUT", path, &bob, Some(json!({}))).await;
    assert_eq!(saved["weekday"], 4);
    assert_eq!(saved["sendHour"], 17);

    // Both cadences are listed and off until the user opts in.
    let (status, body) = call(&router, "GET", "/api/account/briefings", &alice, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let subs = body["subscriptions"].as_array().unwrap();
    assert_eq!(subs.len(), 2, "{body}");
    assert!(subs.iter().all(|s| s["enabled"] == false), "{body}");
    assert_eq!(body["aiAvailable"], true, "{body}");
    assert_eq!(body["emailAvailable"], true, "{body}");
    assert_eq!(body["email"], alice_email.as_str(), "{body}");

    // AI summaries cannot be chosen on a server without a summarizer.
    let plain = app(AppState::new(pool.clone(), jwt.clone(), identity.clone())
        .with_briefing_features(
            Some(SmtpConfig::parse("smtp://127.0.0.1:1", "reports@example.test").unwrap()),
            false,
        ));
    let (status, body) = call(
        &plain,
        "PUT",
        "/api/account/briefings/weekly",
        &alice,
        Some(json!({"aiSummary": true})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // Validation.
    for bad in [
        json!({"timezone": "Mars/Olympus"}),
        json!({"sendHour": 24}),
        json!({"weekday": 0}),
    ] {
        let (status, body) = call(
            &router,
            "PUT",
            "/api/account/briefings/daily",
            &alice,
            Some(bad),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (status, _) = call(
        &router,
        "PUT",
        "/api/account/briefings/daily",
        &alice,
        Some(json!({"unknown":true})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &router,
        "PUT",
        "/api/account/briefings/hourly",
        &alice,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = call(
        &router,
        "PUT",
        "/api/account/briefings/daily",
        &alice,
        Some(json!({"enabled": true, "timezone": "America/Denver", "sendHour": 8})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["aiSummary"], false);
    let next: DateTime<Utc> = body["nextRunAt"].as_str().unwrap().parse().unwrap();

    assert!(
        next > Utc::now() && next <= Utc::now() + Duration::hours(25),
        "{body}"
    );
    let local_hour = next
        .with_timezone(&chrono_tz::America::Denver)
        .format("%H")
        .to_string();
    assert_eq!(local_hour, "08");

    // Preview: deterministic content plus exactly what an AI summarizer would receive.
    let (status, preview) = call(
        &router,
        "GET",
        "/api/account/briefings/daily/preview",
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let text = preview["text"].as_str().unwrap();
    assert!(text.contains("comparison unavailable"), "{text}");
    assert!(text.contains(&site_name), "{text}");
    assert!(!text.contains(&bob_site_name), "{text}");
    assert!(text.contains("best day in a year"), "{text}");
    assert!(text.contains("Improve the title"), "{text}");
    assert!(preview["subject"]
        .as_str()
        .unwrap()
        .starts_with("Daily briefing: "));
    let ai_input = preview["aiInput"].to_string();
    for private in [
        site_name.as_str(),
        "/pricing-guide",
        alice_email.as_str(),
        site.as_str(),
    ] {
        assert!(!ai_input.contains(private), "{private} in {ai_input}");
    }

    // Not due yet: nothing queued.
    let mailer = FakeMailer::default();
    let summarizer = FakeSummarizer::default();
    let now = Utc::now();
    assert_eq!(
        enqueue_briefings(&state, &summarizer, now).await.unwrap(),
        0
    );

    // Due: one email for the period, even when the worker runs twice or overlaps.
    make_due(&pool, alice_id).await;
    let (_, saved) = call(
        &router,
        "PUT",
        "/api/account/briefings/daily",
        &alice,
        Some(json!({"aiSummary": false})),
    )
    .await;
    assert!(
        saved["nextRunAt"]
            .as_str()
            .unwrap()
            .parse::<DateTime<Utc>>()
            .unwrap()
            < Utc::now()
    );
    assert_eq!(
        enqueue_briefings(&state, &summarizer, now).await.unwrap(),
        1
    );
    make_due(&pool, alice_id).await;
    assert_eq!(
        enqueue_briefings(&state, &summarizer, now).await.unwrap(),
        0
    );
    let summary = deliver_briefings(&state, &mailer, Utc::now())
        .await
        .unwrap();
    assert_eq!(summary.delivered, 1, "{summary:?}");
    let cleared: bool = sqlx::query_scalar(
        "SELECT body='' FROM briefing_deliveries WHERE user_id=$1 AND status='delivered'",
    )
    .bind(alice_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(cleared);
    {
        let sent = mailer.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to, alice_email);
        assert!(sent[0].text.contains(&site_name));
        assert!(!sent[0].text.contains("AI SUMMARY"), "AI is opt-in");
        assert!(sent[0]
            .unsubscribe_url
            .starts_with("https://slimlytics.example.test/api/briefings/unsubscribe?token="));
    }
    assert!(
        summarizer.inputs.lock().unwrap().is_empty(),
        "AI not called without opt-in"
    );
    let next_run: DateTime<Utc> = sqlx::query_scalar(
        "SELECT next_run_at FROM briefing_subscriptions WHERE user_id=$1 AND cadence='daily'",
    )
    .bind(alice_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(next_run > now);

    // Weekly with AI opt-in: the summarizer sees aggregates only; a failure falls back.
    let (status, body) = call(
        &router,
        "PUT",
        "/api/account/briefings/weekly",
        &alice,
        Some(json!({"enabled": true, "timezone": "UTC", "sendHour": 7, "weekday": 5, "aiSummary": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["weekday"], 5);
    make_due(&pool, alice_id).await;
    clear_daily_period(&pool, alice_id).await;
    assert_eq!(
        enqueue_briefings(&state, &summarizer, now).await.unwrap(),
        2
    );
    {
        let inputs = summarizer.inputs.lock().unwrap();
        assert_eq!(inputs.len(), 1, "only the opted-in weekly report");
        let raw = inputs[0].to_string();
        assert!(
            !raw.contains(&site_name) && !raw.contains("pricing") && !raw.contains(&alice_email)
        );
    }
    let (with_ai, without_ai): (String, String) = sqlx::query_as(
        "SELECT max(body) FILTER (WHERE period_key LIKE 'weekly:%'),
                max(body) FILTER (WHERE period_key LIKE 'daily:%')
         FROM briefing_deliveries WHERE user_id=$1 AND status='pending'",
    )
    .bind(alice_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(with_ai.contains("Site 1 had a record day."), "{with_ai}");
    assert!(!without_ai.contains("AI SUMMARY"));

    // Failures retry with backoff, then give up; the owner can retry.
    mailer.fail.store(true, Ordering::SeqCst);
    let mut at = Utc::now();
    for attempt in 1..=MAX_ATTEMPTS {
        let s = deliver_briefings(&state, &mailer, at).await.unwrap();
        if attempt < MAX_ATTEMPTS {
            assert_eq!(s.retried, 2, "attempt {attempt}: {s:?}");
        } else {
            assert_eq!(s.failed, 2, "{s:?}");
        }
        at += Duration::hours(7);
    }
    let (status, body) = call(&router, "GET", "/api/account/briefings", &alice, None).await;
    assert_eq!(status, StatusCode::OK);
    let deliveries = body["deliveries"].as_array().unwrap();
    let failed = deliveries
        .iter()
        .find(|d| d["status"] == "failed" && d["cadence"] == "daily")
        .expect("failed delivery listed");
    assert_eq!(failed["attempts"], MAX_ATTEMPTS);
    assert_eq!(failed["lastError"], "SMTP server replied 451");
    assert!(failed.get("body").is_none(), "list stays small");
    let failed_id = failed["id"].as_str().unwrap().to_owned();
    let retry = format!("/api/account/briefings/deliveries/{failed_id}/retry");
    let (status, _) = call(&router, "POST", &retry, &bob, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "other users' deliveries are hidden"
    );
    let (status, body) = call(&router, "POST", &retry, &alice, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "pending");
    mailer.fail.store(false, Ordering::SeqCst);
    let s = deliver_briefings(&state, &mailer, at).await.unwrap();
    assert_eq!(s.delivered, 1, "{s:?}");

    // Unsubscribe without signing in: a bad token is rejected; a good one turns off that email
    // only and cancels what is still queued for it.
    let token = {
        let sent = mailer.sent.lock().unwrap();
        let url = &sent.last().unwrap().unsubscribe_url;
        url.split_once("token=").unwrap().1.to_owned()
    };
    let subscription = verify_unsubscribe_token(&identity, &token).unwrap();
    let (status, _) = anonymous(&router, "/api/briefings/unsubscribe?token=nonsense").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = anonymous(
        &router,
        &format!("/api/briefings/unsubscribe?token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (cadence, enabled): (String, bool) =
        sqlx::query_as("SELECT cadence,enabled FROM briefing_subscriptions WHERE id=$1")
            .bind(subscription)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(body["cadence"], cadence);
    assert!(!enabled);
    let still_enabled: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM briefing_subscriptions WHERE user_id=$1 AND enabled",
    )
    .bind(alice_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still_enabled, 1, "the other cadence stays on");
    let outstanding: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM briefing_deliveries WHERE subscription_id=$1
         AND status IN ('pending','delivering','failed')",
    )
    .bind(subscription)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outstanding, 0);
    // Repeating it is harmless (mail clients may POST more than once).
    let (status, _) = anonymous(
        &router,
        &format!("/api/briefings/unsubscribe?token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // A user who loses access to a site stops seeing it in later briefings.
    sqlx::query("DELETE FROM site_memberships WHERE site_id=$1::uuid")
        .bind(&site)
        .execute(&pool)
        .await
        .unwrap();
    let (status, preview) = call(
        &router,
        "GET",
        "/api/account/briefings/weekly/preview",
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!preview["text"].as_str().unwrap().contains(&site_name));

    // End to end through a real SMTP conversation with a local mail sink.
    let (port, sink) = mail_sink().await;
    let smtp = SmtpMailer {
        config: SmtpConfig::parse(&format!("smtp://127.0.0.1:{port}"), "reports@example.test")
            .unwrap(),
    };
    // Requeue the still-subscribed cadence's failed delivery.
    let requeued = sqlx::query(
        "UPDATE briefing_deliveries d SET status='pending',attempts=0,next_attempt_at=now()
         FROM briefing_subscriptions s
         WHERE s.id=d.subscription_id AND s.enabled AND d.user_id=$1 AND d.status='failed'",
    )
    .bind(alice_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(requeued.rows_affected(), 1);
    let revoked = deliver_briefings(&state, &mailer, Utc::now())
        .await
        .unwrap();
    assert_eq!(
        revoked.cancelled, 1,
        "never retry a snapshot after access is revoked"
    );
    create_site(&router, &alice).await;
    clear_daily_period(&pool, alice_id).await;
    make_due(&pool, alice_id).await;
    summarizer.fail.store(true, Ordering::SeqCst);
    assert_eq!(
        enqueue_briefings(&state, &summarizer, Utc::now())
            .await
            .unwrap(),
        1
    );
    assert_eq!(summarizer.inputs.lock().unwrap().len(), 2);
    let fallback: bool = sqlx::query_scalar(
        "SELECT NOT ai_summary FROM briefing_deliveries WHERE user_id=$1 AND status='pending'",
    )
    .bind(alice_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(fallback);
    let s = deliver_briefings(&state, &smtp, Utc::now()).await.unwrap();
    assert_eq!(s.delivered, 1, "{s:?}");
    let data = sink.await.unwrap();
    assert!(data.contains(&format!("RCPT TO:<{alice_email}>")), "{data}");
    assert!(data.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click"));
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn cross_zone_coverage() {
    let pool = PgPoolOptions::new()
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let state = AppState::new(pool.clone(), random_secret(), random_secret().into_bytes())
        .with_briefing_features(
            Some(SmtpConfig::parse("smtp://127.0.0.1:1", "reports@example.test").unwrap()),
            false,
        );
    let router = app(state.clone());
    let (token, user, email) = register(&router).await;
    confirm_email(&pool, user, &email).await;
    let (site, _) = create_site(&router, &token).await;
    let site = site.parse::<uuid::Uuid>().unwrap();
    sqlx::query("UPDATE sites SET timezone='America/Los_Angeles' WHERE id=$1")
        .bind(site)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO events(site_id,occurred_at,visitor_id,session_id,event_name,url,path,traffic_class) SELECT $1, '2026-03-07 08:00Z'::timestamptz + n * interval '1 minute','same','session','pageview','https://example.test/','/','human' FROM unnest(ARRAY[-1,1]) n").bind(site).execute(&pool).await.unwrap();
    seed_history(&pool, &site.to_string(), "2026-03-09".parse().unwrap()).await;
    sqlx::query(
        "INSERT INTO seo_tasks(site_id,source,kind,dedupe_key,subject,recommended_action,
           potential_clicks,first_period_to,last_period_from,last_period_to,status,snoozed_until)
         VALUES($1,'google','quickWin','expiry','/expiry-guide','Improve the title',37,
                '2026-03-01','2026-03-01','2026-03-01','snoozed','2026-03-08')",
    )
    .bind(site)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO briefing_subscriptions(user_id,cadence,enabled,send_hour,next_run_at) VALUES ($1,'daily',true,7,'2026-03-08 07:00Z'),($1,'weekly',true,7,'2026-03-09 07:00Z')").bind(user).execute(&pool).await.unwrap();
    sqlx::query("UPDATE briefing_subscriptions SET next_run_at='2026-03-02 07:00Z' WHERE user_id=$1 AND cadence='weekly'").bind(user).execute(&pool).await.unwrap();
    for date in [
        "2026-03-02T07:00:00Z",
        "2026-03-08T07:00:00Z",
        "2026-03-09T07:00:00Z",
    ] {
        // A preference save between the two runs does not start a new opt-in.
        if date == "2026-03-09T07:00:00Z" {
            let (status, _) = call(
                &router,
                "PUT",
                "/api/account/briefings/daily",
                &token,
                Some(json!({"aiSummary": false})),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
        enqueue_briefings(&state, &FakeSummarizer::default(), date.parse().unwrap())
            .await
            .unwrap();
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT period_key,body FROM briefing_deliveries WHERE user_id=$1 ORDER BY period_key",
    )
    .bind(user)
    .fetch_all(&pool)
    .await
    .unwrap();
    let keys: Vec<_> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        keys,
        [
            "daily:2026-03-06",
            "daily:2026-03-07",
            "daily:2026-03-08",
            "weekly:2026-02-28",
            "weekly:2026-03-08"
        ]
    );
    assert!(rows.last().unwrap().1.contains("Visitors: 1 ("));
    // March 8 at 07:00 UTC is still March 7 in LA. The next run catches up
    // March 7 analytics, but its recommendations must reflect the expired snooze.
    assert!(!rows[0].1.contains("/expiry-guide"));
    assert!(rows[1].1.contains("/expiry-guide"));
    assert!(rows
        .last()
        .unwrap()
        .1
        .contains("Sun 1 Mar 2026 – Sun 8 Mar 2026"));
    for date in ["2026-10-26T07:00:00Z", "2026-11-02T07:00:00Z"] {
        enqueue_briefings(&state, &FakeSummarizer::default(), date.parse().unwrap())
            .await
            .unwrap();
    }
    let body: String = sqlx::query_scalar(
        "SELECT body FROM briefing_deliveries WHERE user_id=$1 AND period_key='weekly:2026-10-31'",
    )
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(body.contains("Mon 26 Oct 2026 – Sat 31 Oct 2026"));
    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
}

async fn mail_sink() -> (u16, tokio::task::JoinHandle<String>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (read, mut write) = socket.into_split();
        let mut read = BufReader::new(read);
        let mut log = String::new();
        write.write_all(b"220 sink\r\n").await.unwrap();
        let mut in_data = false;
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            log.push_str(&line);
            if in_data {
                if line == ".\r\n" {
                    in_data = false;
                    write.write_all(b"250 queued\r\n").await.unwrap();
                }
                continue;
            }
            match line.trim_end() {
                "DATA" => {
                    in_data = true;
                    write.write_all(b"354 go\r\n").await.unwrap();
                }
                "QUIT" => break,
                _ => write.write_all(b"250 ok\r\n").await.unwrap(),
            }
        }
        log
    });
    (port, handle)
}

async fn confirm_email(pool: &PgPool, user: Uuid, email: &str) {
    sqlx::query(
        "INSERT INTO briefing_email_verifications(user_id,email,code_hash,expires_at,verified_at)
         VALUES($1,$2,repeat('0',64),now(),now())",
    )
    .bind(user)
    .bind(email)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_history(pool: &PgPool, site: &str, today: NaiveDate) {
    // Ordinary days, then a record yesterday.
    for back in 1..=40 {
        let date = today - Duration::days(back);
        let views = if back == 1 { 900 } else { 100 };
        sqlx::query(
            "INSERT INTO daily_site_rollups(site_id,metric_date,page_views,visitors,sessions,
               custom_events,bot_requests,ai_crawler_requests,revenue)
             VALUES($1::uuid,$2,$3,$3/2,$3/2,0,0,0,0)",
        )
        .bind(site)
        .bind(date)
        .bind(views as i64)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn make_due(pool: &PgPool, user: Uuid) {
    sqlx::query(
        "UPDATE briefing_subscriptions SET next_run_at=now()-interval '1 minute'
         WHERE user_id=$1 AND enabled",
    )
    .bind(user)
    .execute(pool)
    .await
    .unwrap();
}

/// Lets the daily briefing be queued again in the same test (a new period).
async fn clear_daily_period(pool: &PgPool, user: Uuid) {
    sqlx::query(
        "UPDATE briefing_deliveries SET period_key=period_key||':'||id::text WHERE user_id=$1",
    )
    .bind(user)
    .execute(pool)
    .await
    .unwrap();
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn register(router: &Router) -> (String, Uuid, String) {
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
    (token, id, email)
}

async fn create_site(router: &Router, token: &str) -> (String, String) {
    let domain = format!("{}.example.test", Uuid::new_v4().simple());
    let name = format!("Site {}", Uuid::new_v4().simple());
    let (status, body) = call(
        router,
        "POST",
        "/api/sites",
        token,
        Some(json!({"name": name, "domain": domain, "timezone": "UTC",
                    "allowed_origins": [format!("https://{domain}")]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (body["id"].as_str().unwrap().to_owned(), name)
}

async fn anonymous(router: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("List-Unsubscribe=One-Click"))
        .unwrap();
    send(router, request).await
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
