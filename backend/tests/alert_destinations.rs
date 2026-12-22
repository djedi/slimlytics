//! Alert destinations (#146): Slack, Discord, Telegram and signed webhooks, exercised against a
//! scripted local transport only. Every user, password, URL token and bot token is generated at
//! runtime; nothing leaves the process.
use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use slimlytics_backend::{
    app,
    destinations::{deliver_destinations, OutboundRequest, OutboundResponse, Transport},
    AppState,
};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::{collections::VecDeque, sync::Mutex};
use tower::ServiceExt;
use uuid::Uuid;

/// Records every request and answers from a script (default: 200 OK).
#[derive(Default)]
struct FixtureTransport {
    script: Mutex<VecDeque<(String, Result<OutboundResponse, String>)>>,
    sent: Mutex<Vec<OutboundRequest>>,
}

impl FixtureTransport {
    /// Scripts the next response for requests whose URL starts with `prefix`.
    fn push(&self, prefix: &str, response: Result<OutboundResponse, String>) {
        self.script
            .lock()
            .unwrap()
            .push_back((prefix.to_owned(), response));
    }
    fn take(&self) -> Vec<OutboundRequest> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }
}

fn reply(code: u16) -> Result<OutboundResponse, String> {
    Ok(OutboundResponse {
        status: code,
        retry_after: None,
        body: String::new(),
    })
}

impl Transport for FixtureTransport {
    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, String> {
        let scripted = {
            let mut script = self.script.lock().unwrap();
            script
                .iter()
                .position(|(prefix, _)| request.url.starts_with(prefix.as_str()))
                .and_then(|index| script.remove(index))
                .map(|(_, response)| response)
        };
        self.sent.lock().unwrap().push(request);
        scripted.unwrap_or_else(|| reply(200))
    }
}

fn token(len: usize) -> String {
    let mut out = String::new();
    while out.len() < len {
        out.push_str(&Uuid::new_v4().simple().to_string());
    }
    out.truncate(len);
    out
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
async fn destinations_validate_filter_deliver_retry_and_revoke() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    let pool = PgPoolOptions::new().connect(&url).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    let identity = random_secret().into_bytes();
    let router = app(AppState::new(
        pool.clone(),
        random_secret(),
        identity.clone(),
    ));
    let transport = FixtureTransport::default();
    let (alice, alice_id) = register(&router).await;
    let (bob, _) = register(&router).await;
    let (carol, carol_id) = register(&router).await;
    let site = create_site(&router, &alice).await;
    let other_site = create_site(&router, &alice).await;
    let bobs_site = create_site(&router, &bob).await;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1::uuid,$2,'viewer')")
        .bind(&site)
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();
    let base = "/api/account/alert-destinations";

    // --- Validation: each kind accepts only its own service's endpoints. ---
    let slack_url = format!(
        "https://hooks.slack.com/services/T{}/B{}/{}",
        token(8).to_uppercase(),
        token(8).to_uppercase(),
        token(24)
    );
    let discord_url = format!(
        "https://discord.com/api/webhooks/{}/{}",
        1_000_000_000 + (Uuid::new_v4().as_u128() % 1_000_000_000) as u64,
        token(60)
    );
    let bot_token = format!(
        "{}:{}",
        100_000 + Uuid::new_v4().as_u128() % 900_000,
        token(35)
    );
    let hook_url = format!("https://hooks.{}.example.com/in/{}", token(6), token(20));
    for bad in [
        json!({"kind": "slack", "name": "x", "url": "https://evil.example.com/services/a/b/c"}),
        json!({"kind": "slack", "name": "x", "url": "http://hooks.slack.com/services/a/b/c"}),
        json!({"kind": "discord", "name": "x", "url": slack_url}),
        json!({"kind": "telegram", "name": "x", "botToken": "not-a-token", "chatId": "1"}),
        json!({"kind": "telegram", "name": "x", "botToken": bot_token, "chatId": "x y"}),
        json!({"kind": "webhook", "name": "x", "url": "https://127.0.0.1/hook"}),
        json!({"kind": "webhook", "name": "x", "url": "https://localhost/hook"}),
        json!({"kind": "sms", "name": "x", "url": hook_url}),
        json!({"kind": "webhook", "name": "x", "url": hook_url, "kinds": ["weather"]}),
        json!({"kind": "webhook", "name": "x", "url": hook_url, "transitions": []}),
    ] {
        let (status, body) = call(&router, "POST", base, &alice, Some(bad.clone())).await;
        assert!(
            status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY,
            "{bad} -> {status} {body}"
        );
        assert!(!body.to_string().contains(&bot_token), "{body}");
    }
    // A site filter may only name sites the caller administers.
    let (status, _) = call(
        &router,
        "POST",
        base,
        &alice,
        Some(json!({"kind": "webhook", "name": "x", "url": hook_url, "siteIds": [bobs_site]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &router,
        "POST",
        base,
        &carol,
        Some(json!({"kind": "webhook", "name": "x", "url": hook_url, "siteIds": [site]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "viewers cannot send site data off Slimlytics"
    );

    // --- Creation: secrets are never echoed; webhooks return a signing secret once. ---
    let (status, slack) = call(
        &router,
        "POST",
        base,
        &alice,
        Some(json!({"kind": "slack", "name": "Ops", "url": slack_url,
                    "siteIds": [site], "kinds": ["trafficDrop"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{slack}");
    assert!(!slack.to_string().contains(&slack_url), "{slack}");
    let (status, discord) = call(
        &router,
        "POST",
        base,
        &alice,
        Some(
            json!({"kind": "discord", "name": "Team", "url": discord_url,
                    "transitions": ["triggered"]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{discord}");
    let (status, telegram) = call(
        &router,
        "POST",
        base,
        &alice,
        Some(
            json!({"kind": "telegram", "name": "Phone", "botToken": bot_token,
                    "chatId": "-1001234567"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{telegram}");
    assert!(!telegram.to_string().contains(&bot_token), "{telegram}");
    let (status, hook) = call(
        &router,
        "POST",
        base,
        &alice,
        Some(json!({"kind": "webhook", "name": "Pager", "url": hook_url, "siteIds": [site]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{hook}");
    let signing_secret = hook["signingSecret"].as_str().unwrap().to_owned();
    assert!(signing_secret.len() >= 32);
    assert!(
        !hook.to_string().contains(&hook_url),
        "only the host is shown: {hook}"
    );
    let (_, listed) = call(&router, "GET", base, &alice, None).await;
    let text = listed.to_string();
    assert_eq!(
        listed["destinations"].as_array().unwrap().len(),
        4,
        "{listed}"
    );
    for secret in [
        &slack_url,
        &discord_url,
        &bot_token,
        &hook_url,
        &signing_secret,
    ] {
        assert!(
            !text.contains(secret.as_str()),
            "secret leaked in list: {listed}"
        );
    }
    // The ciphertext at rest does not contain the secret either.
    let stored: Vec<String> =
        sqlx::query_scalar("SELECT secret_ciphertext FROM alert_destinations WHERE user_id=$1")
            .bind(alice_id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(stored
        .iter()
        .all(|s| !s.contains(&bot_token) && !s.contains("hooks.slack")));
    // Other users see nothing and cannot touch Alice's destinations.
    let (_, bobs) = call(&router, "GET", base, &bob, None).await;
    assert_eq!(bobs["destinations"], json!([]));
    let hook_id = hook["id"].as_str().unwrap().to_owned();
    // Even integration tokens must not distinguish owned IDs from missing IDs.
    let (status, issued) = call(&router,"POST","/api/account/tokens",&alice,Some(json!({"name":"fixture","expiresInDays":1,"allSites":true,"scopes":["integrations:read","integrations:write"]}))).await;
    assert_eq!(status, StatusCode::CREATED);
    for id in [hook_id.clone(), Uuid::new_v4().to_string()] {
        let (status, _) = call(
            &router,
            "POST",
            &format!("{base}/{id}/test"),
            issued["token"].as_str().unwrap(),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    for (method, path) in [
        ("PATCH", format!("{base}/{hook_id}")),
        ("POST", format!("{base}/{hook_id}/test")),
        ("POST", format!("{base}/{hook_id}/revoke")),
        ("DELETE", format!("{base}/{hook_id}")),
    ] {
        let (status, _) = call(&router, method, &path, &bob, Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }

    // --- Test delivery: queued, sent once, signed; a second concurrent test is refused. ---
    let (status, body) = call(
        &router,
        "POST",
        &format!("{base}/{hook_id}/test"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (status, _) = call(
        &router,
        "POST",
        &format!("{base}/{hook_id}/test"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let summary = deliver_destinations(&pool, &identity, &transport, Utc::now())
        .await
        .unwrap();
    assert_eq!(summary.delivered, 1, "{summary:?}");
    let sent = transport.take();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, hook_url);
    verify_signature(&sent[0], &signing_secret);
    let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
    assert_eq!(body["type"], "slimlytics.test");

    // --- Fan-out with per-destination filters. ---
    let site_rule = insert_rule(&pool, alice_id, &site, "trafficDrop").await;
    let other_rule = insert_rule(&pool, alice_id, &other_site, "firstVisitor").await;
    insert_notification(
        &pool,
        site_rule,
        alice_id,
        &site,
        "trafficDrop",
        "triggered",
        "Example <!channel> & co",
    )
    .await;
    insert_notification(
        &pool,
        other_rule,
        alice_id,
        &other_site,
        "firstVisitor",
        "triggered",
        "First",
    )
    .await;
    insert_notification(
        &pool,
        site_rule,
        alice_id,
        &site,
        "trafficDrop",
        "recovered",
        "Back",
    )
    .await;
    let summary = deliver_destinations(&pool, &identity, &transport, Utc::now())
        .await
        .unwrap();
    let sent = transport.take();
    let count = |prefix: &str| sent.iter().filter(|r| r.url.starts_with(prefix)).count();
    // Slack: site + trafficDrop filter → trigger and recovery for `site`.
    assert_eq!(count("https://hooks.slack.com/"), 2, "{summary:?}");
    // Discord: all sites, triggers only.
    assert_eq!(count("https://discord.com/"), 2);
    // Telegram: everything.
    assert_eq!(count("https://api.telegram.org/"), 3);
    // Webhook: `site` only.
    assert_eq!(count(&hook_url), 2);
    assert_eq!(summary.delivered, 9, "{summary:?}");
    let slack_body: Value =
        serde_json::from_slice(&sent.iter().find(|r| r.url == slack_url).unwrap().body).unwrap();
    let slack_text = slack_body["text"].as_str().unwrap();
    assert!(
        slack_text.contains("&lt;!channel&gt; &amp; co"),
        "{slack_text}"
    );
    let discord_body: Value =
        serde_json::from_slice(&sent.iter().find(|r| r.url == discord_url).unwrap().body).unwrap();
    assert_eq!(discord_body["allowed_mentions"]["parse"], json!([]));
    let telegram_request = sent
        .iter()
        .find(|r| r.url.starts_with("https://api.telegram.org/"))
        .unwrap();
    assert_eq!(
        telegram_request.url,
        format!("https://api.telegram.org/bot{bot_token}/sendMessage")
    );
    let telegram_body: Value = serde_json::from_slice(&telegram_request.body).unwrap();
    assert_eq!(telegram_body["chat_id"], "-1001234567");
    assert!(telegram_body.get("parse_mode").is_none());
    for request in sent.iter().filter(|r| r.url == hook_url) {
        verify_signature(request, &signing_secret);
    }
    // Re-running never duplicates.
    deliver_destinations(&pool, &identity, &transport, Utc::now())
        .await
        .unwrap();
    assert!(transport.take().is_empty());

    // --- Rate limits honour Retry-After; failures back off; retries are bounded. ---
    insert_notification(
        &pool,
        site_rule,
        alice_id,
        &site,
        "trafficDrop",
        "triggered",
        "Again",
    )
    .await;
    const SLACK: &str = "https://hooks.slack.com/";
    const DISCORD: &str = "https://discord.com/";
    const TELEGRAM: &str = "https://api.telegram.org/";
    transport.push(
        SLACK,
        Ok(OutboundResponse {
            status: 429,
            retry_after: Some(30),
            body: String::new(),
        }),
    );
    transport.push(DISCORD, reply(503));
    transport.push(
        TELEGRAM,
        Err(format!("connection reset while sending to bot{bot_token}")),
    );
    let now = Utc::now();
    let summary = deliver_destinations(&pool, &identity, &transport, now)
        .await
        .unwrap();
    assert_eq!(transport.take().len(), 4);
    assert_eq!(summary.delivered, 1, "{summary:?}");
    assert_eq!(summary.retried, 3, "{summary:?}");
    let rate_limited: (String, chrono::DateTime<Utc>, Option<String>) = sqlx::query_as(
        "SELECT status,next_attempt_at,last_error FROM alert_destination_deliveries
         WHERE last_error LIKE '%rate limited%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rate_limited.0, "pending");
    let wait = (rate_limited.1 - now).num_seconds();
    assert!((29..=31).contains(&wait), "Retry-After honoured: {wait}");
    // Errors are stored without secrets.
    let errors: Vec<Option<String>> =
        sqlx::query_scalar("SELECT last_error FROM alert_destination_deliveries")
            .fetch_all(&pool)
            .await
            .unwrap();
    for error in errors.iter().flatten() {
        assert!(!error.contains(&bot_token), "{error}");
        assert!(!error.contains(&slack_url), "{error}");
    }
    // Keep failing: give up after the bounded number of attempts.
    for step in 1..=10 {
        for prefix in [SLACK, DISCORD, TELEGRAM] {
            transport.push(prefix, reply(500));
        }
        deliver_destinations(
            &pool,
            &identity,
            &transport,
            now + chrono::Duration::hours(7 * step),
        )
        .await
        .unwrap();
    }
    transport.script.lock().unwrap().clear();
    transport.take();
    let outstanding: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_destination_deliveries WHERE status IN ('pending','delivering')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outstanding, 0);
    let attempts: Vec<i32> = sqlx::query_scalar(
        "SELECT attempts FROM alert_destination_deliveries WHERE status='failed'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(attempts.len(), 3);
    assert!(attempts
        .iter()
        .all(|a| *a == slimlytics_backend::destinations::MAX_ATTEMPTS));

    // Narrowing a filter must also stop already queued alerts.
    insert_notification(
        &pool,
        other_rule,
        alice_id,
        &other_site,
        "firstVisitor",
        "triggered",
        "Excluded",
    )
    .await;
    slimlytics_backend::destinations::fan_out(&pool, Utc::now())
        .await
        .unwrap();
    let (status, _) = call(
        &router,
        "PATCH",
        &format!("{base}/{}", discord["id"].as_str().unwrap()),
        &alice,
        Some(json!({"siteIds": [site]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    deliver_destinations(&pool, &identity, &transport, Utc::now())
        .await
        .unwrap();
    assert!(!transport.take().iter().any(|r| r.url == discord_url));

    // --- Permanent rejection (revoked upstream) disables the destination. ---
    insert_notification(
        &pool,
        site_rule,
        alice_id,
        &site,
        "trafficDrop",
        "recovered",
        "Ok",
    )
    .await;
    transport.push(SLACK, reply(404));
    deliver_destinations(
        &pool,
        &identity,
        &transport,
        now + chrono::Duration::days(3),
    )
    .await
    .unwrap();
    transport.take();
    let slack_id = slack["id"].as_str().unwrap();
    let (_, listed) = call(&router, "GET", base, &alice, None).await;
    let slack_now = listed["destinations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == slack_id)
        .unwrap()
        .clone();
    assert_eq!(slack_now["status"], "disabled", "{slack_now}");
    assert!(slack_now["lastError"].as_str().unwrap().contains("404"));
    // Re-enabling resumes for new notifications only.
    let (status, body) = call(
        &router,
        "PATCH",
        &format!("{base}/{slack_id}"),
        &alice,
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "active");

    // --- Disable, rotate and revoke. ---
    let telegram_id = telegram["id"].as_str().unwrap();
    let (status, body) = call(
        &router,
        "PATCH",
        &format!("{base}/{telegram_id}"),
        &alice,
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "disabled");
    let (status, rotated) = call(
        &router,
        "POST",
        &format!("{base}/{hook_id}/rotate-secret"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rotated}");
    let new_secret = rotated["signingSecret"].as_str().unwrap().to_owned();
    assert_ne!(new_secret, signing_secret);
    insert_notification(
        &pool,
        site_rule,
        alice_id,
        &site,
        "trafficDrop",
        "triggered",
        "Late",
    )
    .await;
    deliver_destinations(
        &pool,
        &identity,
        &transport,
        Utc::now() + chrono::Duration::days(4),
    )
    .await
    .unwrap();
    let sent = transport.take();
    assert!(
        !sent
            .iter()
            .any(|r| r.url.starts_with("https://api.telegram.org/")),
        "disabled destinations receive nothing"
    );
    let to_hook = sent
        .iter()
        .find(|r| r.url == hook_url)
        .expect("webhook delivery");
    verify_signature(to_hook, &new_secret);
    let (status, body) = call(
        &router,
        "POST",
        &format!("{base}/{hook_id}/revoke"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "revoked");
    let secret: Option<String> =
        sqlx::query_scalar("SELECT secret_ciphertext FROM alert_destinations WHERE id=$1::uuid")
            .bind(&hook_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(secret.is_none(), "revocation erases the stored secret");
    for (method, path, body) in [
        (
            "PATCH",
            format!("{base}/{hook_id}"),
            Some(json!({"enabled": true})),
        ),
        ("POST", format!("{base}/{hook_id}/test"), None),
        ("POST", format!("{base}/{hook_id}/rotate-secret"), None),
    ] {
        let (status, _) = call(&router, method, &path, &alice, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{method} {path}");
    }
    let (status, _) = call(
        &router,
        "DELETE",
        &format!("{base}/{hook_id}"),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // --- Viewers never send site data off Slimlytics, even without a site filter. ---
    let (status, carols) = call(
        &router,
        "POST",
        base,
        &carol,
        Some(json!({"kind": "webhook", "name": "Mine", "url": hook_url})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{carols}");
    let carol_rule = insert_rule(&pool, carol_id, &site, "trafficDrop").await;
    insert_notification(
        &pool,
        carol_rule,
        carol_id,
        &site,
        "trafficDrop",
        "triggered",
        "Hi",
    )
    .await;
    deliver_destinations(
        &pool,
        &identity,
        &transport,
        Utc::now() + chrono::Duration::days(5),
    )
    .await
    .unwrap();
    assert!(
        !transport
            .take()
            .iter()
            .any(|r| r.body.windows(2).any(|w| w == b"Hi")),
        "viewer notifications are not fanned out"
    );
    let fanned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_destination_deliveries d JOIN alert_destinations a
         ON a.id=d.destination_id WHERE a.user_id=$1",
    )
    .bind(carol_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(fanned, 0);

    // Promote Carol and change her destination while the fixture is handling a real send.
    sqlx::query("UPDATE site_memberships SET role='admin' WHERE user_id=$1")
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();
    let path = format!("{base}/{}", carols["id"].as_str().unwrap());
    struct ResumeDuringPost<'a>(&'a Router, &'a str, &'a str);
    impl Transport for ResumeDuringPost<'_> {
        async fn post(&self, _: OutboundRequest) -> Result<OutboundResponse, String> {
            for enabled in [false, true] {
                assert_eq!(
                    call(
                        self.0,
                        "PATCH",
                        self.1,
                        self.2,
                        Some(json!({"enabled":enabled}))
                    )
                    .await
                    .0,
                    StatusCode::OK
                );
            }
            reply(404)
        }
    }
    let stale = deliver_destinations(
        &pool,
        &identity,
        &ResumeDuringPost(&router, &path, &carol),
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(stale.queued, 1);
    assert_eq!(stale.failed, 0);
    sqlx::query("UPDATE alert_destinations SET consecutive_failures=2 WHERE user_id=$1")
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&router, "POST", &format!("{path}/test"), &carol, None)
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        deliver_destinations(&pool, &identity, &transport, Utc::now())
            .await
            .unwrap()
            .delivered,
        1
    );
    transport.take();
    assert_eq!(
        sqlx::query_scalar::<_, i32>(
            "SELECT consecutive_failures FROM alert_destinations WHERE user_id=$1"
        )
        .bind(carol_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );

    insert_notification(
        &pool,
        carol_rule,
        carol_id,
        &site,
        "trafficDrop",
        "triggered",
        "Queued",
    )
    .await;
    assert_eq!(
        slimlytics_backend::destinations::fan_out(&pool, Utc::now())
            .await
            .unwrap(),
        1
    );
    struct RotateDuringPost<'a>(&'a Router, &'a str, &'a str);
    impl Transport for RotateDuringPost<'_> {
        async fn post(&self, _: OutboundRequest) -> Result<OutboundResponse, String> {
            let (status, _) = call(
                self.0,
                "POST",
                &format!("{}/rotate-secret", self.1),
                self.2,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            reply(503)
        }
    }
    let rotated = deliver_destinations(
        &pool,
        &identity,
        &RotateDuringPost(&router, &path, &carol),
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(rotated.retried, 1);
    let (status, changed) = call(
        &router,
        "PATCH",
        &path,
        &carol,
        Some(json!({"url":format!("https://fixture.example.com/{}", token(20))})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(changed["recentDeliveries"][0]["status"], "cancelled");
    insert_notification(
        &pool,
        carol_rule,
        carol_id,
        &site,
        "trafficDrop",
        "triggered",
        "Replacement",
    )
    .await;
    assert_eq!(
        slimlytics_backend::destinations::fan_out(&pool, Utc::now())
            .await
            .unwrap(),
        1
    );
    sqlx::query("UPDATE users SET disabled_at=now() WHERE id=$1")
        .bind(carol_id)
        .execute(&pool)
        .await
        .unwrap();
    insert_notification(
        &pool,
        carol_rule,
        carol_id,
        &site,
        "trafficDrop",
        "triggered",
        "Disabled",
    )
    .await;
    let blocked = deliver_destinations(&pool, &identity, &transport, Utc::now())
        .await
        .unwrap();
    assert_eq!((blocked.queued, blocked.cancelled), (0, 1));
    assert!(transport.take().is_empty());
}

fn verify_signature(request: &OutboundRequest, secret: &str) {
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let timestamp = header("x-slimlytics-timestamp");
    let signature = header("x-slimlytics-signature");
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(&request.body);
    let expected = format!("v1={}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()));
    assert_eq!(signature, expected);
    assert!(!header("x-slimlytics-delivery").is_empty());
}

async fn insert_rule(pool: &PgPool, user: Uuid, site: &str, kind: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO alert_rules(user_id,site_id,kind,enabled,threshold,cooldown_minutes)
         VALUES($1,$2::uuid,$3,true,1,0) RETURNING id",
    )
    .bind(user)
    .bind(site)
    .bind(kind)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn insert_notification(
    pool: &PgPool,
    rule: Uuid,
    user: Uuid,
    site: &str,
    kind: &str,
    transition: &str,
    title: &str,
) {
    let payload = json!({
        "type": "slimlytics.alert", "kind": kind, "transition": transition,
        "site": {"id": site, "name": "Fixture", "domain": "fixture.example.test"},
        "title": title, "value": 1, "threshold": 1, "unit": "none", "detail": {},
        "occurredAt": Utc::now(), "link": "/app"
    });
    sqlx::query(
        "INSERT INTO alert_notifications(rule_id,user_id,site_id,kind,transition,dedupe_key,channel,payload,status)
         VALUES($1,$2,$3::uuid,$4,$5,$6,'inApp',$7,'delivered')",
    )
    .bind(rule)
    .bind(user)
    .bind(site)
    .bind(kind)
    .bind(transition)
    .bind(Uuid::new_v4().to_string())
    .bind(payload)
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
