//! Alert destinations (#146): deliver alert notifications to Slack, Discord, Telegram and signed
//! generic webhooks, in addition to the rule's own in-app or webhook channel (#144).
//!
//! A destination belongs to one user. Its credential (a webhook URL or a Telegram bot token) is
//! encrypted at rest, never returned by the API, erased on revocation, and redacted from stored
//! errors. Each notification the user receives is fanned out once to every active destination
//! whose filters (sites, alert kinds, transitions) match, into a durable per-destination queue
//! with bounded retries that honours upstream rate limits. Only notifications for sites the user
//! owns or administers leave Slimlytics.
use crate::{
    search_console::{decrypt_token, encrypt_token},
    webhooks::{post_public_json, validate_webhook_url},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::PgPool;
use std::future::Future;
use url::Url;
use uuid::Uuid;

/// Attempts per delivery before it is marked `failed`.
pub const MAX_ATTEMPTS: i32 = 5;
/// Consecutive failed deliveries after which a destination is disabled.
pub const MAX_CONSECUTIVE_FAILURES: i32 = 3;
/// Longest upstream `Retry-After` we wait for before the next attempt.
pub const MAX_RETRY_AFTER_SECONDS: u64 = 3600;
pub const MAX_DESTINATIONS_PER_USER: i64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationKind {
    Slack,
    Discord,
    Telegram,
    Webhook,
}

impl DestinationKind {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "slack" => Self::Slack,
            "discord" => Self::Discord,
            "telegram" => Self::Telegram,
            "webhook" => Self::Webhook,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slack => "slack",
            Self::Discord => "discord",
            Self::Telegram => "telegram",
            Self::Webhook => "webhook",
        }
    }
}

/// The credential of a destination. Serialized as JSON and encrypted before storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credential {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
}

impl Credential {
    /// Strings that must never appear in stored errors or API responses.
    fn secrets(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(url) = &self.url {
            out.push(url.clone());
            // The path of a chat webhook *is* its secret; redact it on its own too.
            if let Ok(parsed) = Url::parse(url) {
                out.push(parsed.path().to_owned());
                for segment in parsed.path_segments().into_iter().flatten() {
                    if segment.len() >= 8 {
                        out.push(segment.to_owned());
                    }
                }
            }
        }
        if let Some(token) = &self.bot_token {
            out.push(token.clone());
            if let Some((_, secret)) = token.split_once(':') {
                out.push(secret.to_owned());
            }
        }
        out
    }
}

fn plain_url(value: &str) -> Result<Url, String> {
    if value.len() > 2048 {
        return Err("url is too long".into());
    }
    let url = Url::parse(value.trim()).map_err(|_| "url is not a valid URL".to_owned())?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port().is_some()
    {
        return Err("url must be an https URL without credentials, port or fragment".into());
    }
    Ok(url)
}

fn token_segment(segment: &str, min: usize) -> bool {
    segment.len() >= min
        && segment.len() <= 128
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Validates a destination's credential for its kind and returns it with a display hint that
/// contains no secret material.
pub fn validate(
    kind: DestinationKind,
    url: Option<&str>,
    bot_token: Option<&str>,
    chat_id: Option<&str>,
) -> Result<(Credential, String), String> {
    let only_url = |url: Option<&str>| -> Result<String, String> {
        if bot_token.is_some() || chat_id.is_some() {
            return Err("botToken and chatId are only for telegram".into());
        }
        url.map(|u| u.trim().to_owned())
            .ok_or_else(|| "url is required".to_owned())
    };
    match kind {
        DestinationKind::Slack => {
            let raw = only_url(url)?;
            let parsed = plain_url(&raw)?;
            let segments: Vec<_> = parsed.path_segments().into_iter().flatten().collect();
            let valid = parsed.host_str() == Some("hooks.slack.com")
                && parsed.query().is_none()
                && matches!(segments.first(), Some(&"services") | Some(&"triggers"))
                && segments.len() >= 3
                && segments[1..].iter().all(|s| token_segment(s, 1));
            if !valid {
                return Err(
                    "url must be a Slack incoming webhook (https://hooks.slack.com/services/…)"
                        .into(),
                );
            }
            Ok((
                Credential {
                    url: Some(raw),
                    bot_token: None,
                    chat_id: None,
                },
                "hooks.slack.com".into(),
            ))
        }
        DestinationKind::Discord => {
            let raw = only_url(url)?;
            let parsed = plain_url(&raw)?;
            let segments: Vec<_> = parsed.path_segments().into_iter().flatten().collect();
            let host_ok = matches!(
                parsed.host_str(),
                Some("discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com")
            );
            let valid = host_ok
                && parsed.query().is_none()
                && segments.len() == 4
                && segments[0] == "api"
                && segments[1] == "webhooks"
                && !segments[2].is_empty()
                && segments[2].len() <= 24
                && segments[2].bytes().all(|b| b.is_ascii_digit())
                && token_segment(segments[3], 20);
            if !valid {
                return Err(
                    "url must be a Discord webhook (https://discord.com/api/webhooks/…)".into(),
                );
            }
            let hint = format!("discord webhook {}", segments[2]);
            Ok((
                Credential {
                    url: Some(raw),
                    bot_token: None,
                    chat_id: None,
                },
                hint,
            ))
        }
        DestinationKind::Telegram => {
            if url.is_some() {
                return Err("telegram uses botToken and chatId, not url".into());
            }
            let token = bot_token
                .map(str::trim)
                .ok_or_else(|| "botToken is required".to_owned())?;
            let chat = chat_id
                .map(str::trim)
                .ok_or_else(|| "chatId is required".to_owned())?;
            let token_ok = token.split_once(':').is_some_and(|(id, secret)| {
                (3..=15).contains(&id.len())
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && token_segment(secret, 30)
            });
            if !token_ok {
                return Err("botToken must look like 123456:ABC… (from @BotFather)".into());
            }
            let numeric = chat.strip_prefix('-').unwrap_or(chat);
            let chat_ok = (!numeric.is_empty()
                && numeric.len() <= 20
                && numeric.bytes().all(|b| b.is_ascii_digit()))
                || chat.strip_prefix('@').is_some_and(|name| {
                    (5..=32).contains(&name.len())
                        && name.starts_with(|c: char| c.is_ascii_alphabetic())
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                });
            if !chat_ok {
                return Err("chatId must be a numeric chat id or an @channel name".into());
            }
            let bot = token.split_once(':').map(|(id, _)| id).unwrap_or_default();
            Ok((
                Credential {
                    url: None,
                    bot_token: Some(token.to_owned()),
                    chat_id: Some(chat.to_owned()),
                },
                format!("bot {bot} → chat {chat}"),
            ))
        }
        DestinationKind::Webhook => {
            let raw = only_url(url)?;
            if raw.len() > 2048 {
                return Err("url is too long".into());
            }
            let parsed = validate_webhook_url(&raw).map_err(|m| m.replace("webhookUrl", "url"))?;
            // URL hosts are ASCII. Keep the domain suffix within target_hint's 200 characters.
            let host = parsed.host_str().unwrap_or_default();
            let host = if host.len() > 190 {
                format!("…{}", &host[host.len() - 189..])
            } else {
                host.to_owned()
            };
            Ok((
                Credential {
                    url: Some(raw),
                    bot_token: None,
                    chat_id: None,
                },
                format!("https://{host}/…"),
            ))
        }
    }
}

/// Which notifications a destination receives. Empty `sites`/`kinds` mean "all".
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub sites: Vec<Uuid>,
    pub kinds: Vec<String>,
    pub transitions: Vec<String>,
}

impl Filter {
    pub fn matches(&self, site: Uuid, kind: &str, transition: &str) -> bool {
        (self.sites.is_empty() || self.sites.contains(&site))
            && (self.kinds.is_empty() || self.kinds.iter().any(|k| k == kind))
            && self.transitions.iter().any(|t| t == transition)
    }
}

/// The key credentials are encrypted with, derived from the identity secret.
pub fn credential_key(identity_secret: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(identity_secret).expect("valid HMAC key");
    mac.update(b"slimlytics-alert-destination-credential-key");
    mac.finalize().into_bytes().into()
}

pub fn seal(identity_secret: &[u8], credential: &Credential) -> Result<String, &'static str> {
    let plain = serde_json::to_string(credential).map_err(|_| "invalid credential")?;
    encrypt_token(&credential_key(identity_secret), &plain)
}

pub fn open(identity_secret: &[u8], sealed: &str) -> Result<Credential, &'static str> {
    let plain = decrypt_token(&credential_key(identity_secret), sealed)?;
    serde_json::from_str(&plain).map_err(|_| "invalid credential")
}

/// The secret a generic webhook destination signs with. Rotating bumps `version`.
pub fn signing_secret(identity_secret: &[u8], destination: Uuid, version: i32) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(identity_secret).expect("valid HMAC key");
    mac.update(b"slimlytics-alert-destination-signing|");
    mac.update(destination.as_bytes());
    mac.update(&version.to_be_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

/// `v1=` base64url HMAC-SHA256 of `"{timestamp}.{body}"`.
pub fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("valid HMAC key");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("v1={}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
}

/// Replaces credential material, and anything that looks like a long token, with `[redacted]`.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    let mut secrets: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|s| s.len() >= 6)
        .collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secrets {
        out = out.replace(secret, "[redacted]");
    }
    // Defence in depth: long opaque runs (tokens, signatures) never belong in an error message.
    let mut cleaned = String::with_capacity(out.len());
    let mut run = String::new();
    let flush = |run: &mut String, cleaned: &mut String| {
        if run.len() >= 24 && run.bytes().any(|b| b.is_ascii_digit()) {
            cleaned.push_str("[redacted]");
        } else {
            cleaned.push_str(run);
        }
        run.clear();
    };
    for c in out.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':') {
            run.push(c);
        } else {
            flush(&mut run, &mut cleaned);
            cleaned.push(c);
        }
    }
    flush(&mut run, &mut cleaned);
    cleaned.chars().take(300).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundResponse {
    pub status: u16,
    /// Seconds from a `Retry-After` header, when present.
    pub retry_after: Option<u64>,
    /// At most a few KiB of the response body (used for rate-limit hints only).
    pub body: String,
}

/// Sends one HTTP POST. [`HttpTransport`] in production; tests use local fixtures.
pub trait Transport {
    fn post(
        &self,
        request: OutboundRequest,
    ) -> impl Future<Output = Result<OutboundResponse, String>> + Send;
}

/// HTTPS to public addresses only, no redirects, 10-second timeout.
pub struct HttpTransport;

impl Transport for HttpTransport {
    async fn post(&self, request: OutboundRequest) -> Result<OutboundResponse, String> {
        let (status, retry_after, body) =
            post_public_json(&request.url, &request.headers, request.body).await?;
        Ok(OutboundResponse {
            status,
            retry_after,
            body,
        })
    }
}

fn escape_slack(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A one-line, plain-text summary of a notification payload for chat services.
pub fn message_text(payload: &Value) -> String {
    let title = payload["title"].as_str().unwrap_or("Slimlytics alert");
    let site = payload["site"]["name"].as_str().unwrap_or_default();
    let domain = payload["site"]["domain"].as_str().unwrap_or_default();
    let prefix = match (payload["type"].as_str(), payload["transition"].as_str()) {
        (Some("slimlytics.test"), _) => "Test",
        (_, Some("recovered")) => "Recovered",
        _ => "Alert",
    };
    let place = match (site.is_empty(), domain.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!(" · {site}"),
        (true, false) => format!(" · {domain}"),
        (false, false) => format!(" · {site} ({domain})"),
    };
    truncate(&format!("[Slimlytics] {prefix}{place}: {title}"), 1500)
}

/// Builds the request for a destination. Chat messages carry only the summary line; generic
/// webhooks receive the full (aggregate-only) payload, signed with a timestamp.
pub fn render(
    kind: DestinationKind,
    credential: &Credential,
    payload: &Value,
    delivery: Uuid,
    signing_secret: Option<&str>,
    now: DateTime<Utc>,
) -> Result<OutboundRequest, String> {
    let text = message_text(payload);
    let json_headers = vec![("content-type".to_owned(), "application/json".to_owned())];
    let url = || {
        credential
            .url
            .clone()
            .ok_or_else(|| "missing url".to_owned())
    };
    Ok(match kind {
        DestinationKind::Slack => OutboundRequest {
            url: url()?,
            headers: json_headers,
            body: serde_json::to_vec(&json!({ "text": escape_slack(&text) }))
                .map_err(|e| e.to_string())?,
        },
        DestinationKind::Discord => OutboundRequest {
            url: url()?,
            headers: json_headers,
            body: serde_json::to_vec(&json!({
                "content": truncate(&text, 2000),
                "allowed_mentions": { "parse": [] },
            }))
            .map_err(|e| e.to_string())?,
        },
        DestinationKind::Telegram => {
            let token = credential.bot_token.as_deref().ok_or("missing botToken")?;
            let chat = credential.chat_id.as_deref().ok_or("missing chatId")?;
            OutboundRequest {
                url: format!("https://api.telegram.org/bot{token}/sendMessage"),
                headers: json_headers,
                body: serde_json::to_vec(&json!({
                    "chat_id": chat,
                    "text": text,
                    "disable_web_page_preview": true,
                }))
                .map_err(|e| e.to_string())?,
            }
        }
        DestinationKind::Webhook => {
            let secret = signing_secret.ok_or("missing signing secret")?;
            let mut body = payload.clone();
            if let Some(object) = body.as_object_mut() {
                object.insert("deliveryId".into(), json!(delivery));
            }
            let body = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
            let timestamp = now.timestamp();
            let mut headers = json_headers;
            headers.push(("x-slimlytics-delivery".into(), delivery.to_string()));
            headers.push(("x-slimlytics-timestamp".into(), timestamp.to_string()));
            headers.push((
                "x-slimlytics-signature".into(),
                sign(secret, timestamp, &body),
            ));
            OutboundRequest {
                url: url()?,
                headers,
                body,
            }
        }
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Delivered,
    /// Try again after the delay (subject to [`MAX_ATTEMPTS`]).
    Retry {
        after: Duration,
        error: String,
    },
    /// Do not retry. `revoked` means the service says the destination no longer exists or the
    /// credential was rejected, so the destination itself is disabled.
    Fail {
        error: String,
        revoked: bool,
    },
}

/// Exponential backoff: 1, 4, 16, 64 minutes, capped at 6 hours.
pub fn backoff(attempts: i32) -> Duration {
    crate::alerts::retry_delay(attempts)
}

fn body_retry_after(body: &str) -> Option<u64> {
    let value: Value = serde_json::from_str(body).ok()?;
    let seconds = value["parameters"]["retry_after"]
        .as_f64()
        .or_else(|| value["retry_after"].as_f64())?;
    (seconds.is_finite() && seconds >= 0.0).then(|| seconds.ceil() as u64)
}

/// Interprets a response. `attempts` counts this attempt.
pub fn classify(result: Result<OutboundResponse, String>, attempts: i32) -> Outcome {
    match result {
        Err(error) => Outcome::Retry {
            after: backoff(attempts),
            error: format!("request failed: {error}"),
        },
        Ok(response) => match response.status {
            200..=299 => Outcome::Delivered,
            429 => {
                let seconds = response
                    .retry_after
                    .or_else(|| body_retry_after(&response.body))
                    .map(|s| s.clamp(1, MAX_RETRY_AFTER_SECONDS) as i64);
                Outcome::Retry {
                    after: seconds.map(Duration::seconds).unwrap_or_else(|| backoff(attempts)),
                    error: "rate limited (HTTP 429)".into(),
                }
            }
            408 | 425 | 500..=599 => Outcome::Retry {
                after: backoff(attempts),
                error: format!("destination returned HTTP {}", response.status),
            },
            status @ (401 | 403 | 404 | 410) => Outcome::Fail {
                error: format!(
                    "destination rejected the delivery (HTTP {status}); it may have been deleted or its credential revoked"
                ),
                revoked: true,
            },
            status => Outcome::Fail {
                error: format!("destination rejected the delivery (HTTP {status})"),
                revoked: false,
            },
        },
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliverySummary {
    pub queued: u64,
    pub delivered: u64,
    pub retried: u64,
    pub failed: u64,
    pub cancelled: u64,
}

/// Queues matching notifications for every active destination. Idempotent.
pub async fn fan_out(pool: &PgPool, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
    // Only notifications created while the destination was active (and in the last week, which
    // bounds the scan), for sites the user still owns or administers; cancelled notifications
    // are never forwarded. New deliveries are due at the worker's `now`.
    let result = sqlx::query(
        "INSERT INTO alert_destination_deliveries(destination_id,notification_id,user_id,payload,
           next_attempt_at)
         SELECT d.id,n.id,d.user_id,n.payload,$1
         FROM alert_notifications n
         JOIN alert_destinations d ON d.user_id=n.user_id AND d.status='active'
         JOIN users u ON u.id=d.user_id AND u.disabled_at IS NULL
         JOIN site_memberships m ON m.site_id=n.site_id AND m.user_id=n.user_id
           AND m.role IN ('owner','admin')
         WHERE n.created_at>=d.active_since AND n.created_at>$1-interval '7 days'
           AND n.status<>'cancelled'
           AND (cardinality(d.site_ids)=0 OR n.site_id=ANY(d.site_ids))
           AND (cardinality(d.kinds)=0 OR n.kind=ANY(d.kinds))
           AND n.transition=ANY(d.transitions)
           AND NOT EXISTS (SELECT 1 FROM alert_destination_deliveries existing
             WHERE existing.destination_id=d.id AND existing.notification_id=n.id)
         ORDER BY n.enqueue_order
         ON CONFLICT (destination_id,notification_id) DO NOTHING",
    )
    .bind(now)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

type Claim = (Uuid, Uuid, bool, Value, i32);
type Target = (String, Option<String>, i32, DateTime<Utc>);

/// Fans out new notifications, then delivers due destination deliveries. Each delivery is
/// claimed with a lease, so concurrent workers never send the same one twice at once and a
/// crashed worker's claim is retried later.
pub async fn deliver_destinations(
    pool: &PgPool,
    identity_secret: &[u8],
    transport: &impl Transport,
    now: DateTime<Utc>,
) -> Result<DeliverySummary, sqlx::Error> {
    let mut summary = DeliverySummary {
        queued: fan_out(pool, now).await?,
        ..Default::default()
    };
    let started = std::time::Instant::now();
    for _ in 0..200 {
        if started.elapsed().as_secs() >= 40 {
            break;
        }
        let attempt_started = std::time::Instant::now();
        let now = now + Duration::milliseconds(started.elapsed().as_millis() as i64);
        let lease = now + Duration::minutes(2);
        // Within a destination, deliveries go out in order; tests jump the queue.
        let claimed: Option<Claim> = sqlx::query_as(
            "UPDATE alert_destination_deliveries SET status='delivering',locked_until=$2
             WHERE id=(
               SELECT x.id FROM alert_destination_deliveries x
               WHERE ((x.status='pending' AND x.next_attempt_at<=$1)
                  OR (x.status='delivering' AND x.locked_until<=$1))
                 AND (x.is_test OR NOT EXISTS (
                   SELECT 1 FROM alert_destination_deliveries prior
                   WHERE prior.destination_id=x.destination_id AND NOT prior.is_test
                     AND prior.enqueue_order<x.enqueue_order
                     AND prior.status IN ('pending','delivering')))
               ORDER BY x.next_attempt_at,x.enqueue_order LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING id,destination_id,is_test,payload,attempts",
        )
        .bind(now)
        .bind(lease)
        .fetch_optional(pool)
        .await?;
        let Some((id, destination, is_test, payload, attempts)) = claimed else {
            break;
        };
        // Re-check the destination and, for real alerts, the user's right to send site data.
        let target: Option<Target> = sqlx::query_as(
            "SELECT d.kind,d.secret_ciphertext,d.signing_version,d.active_since
             FROM alert_destination_deliveries x
             JOIN alert_destinations d ON d.id=x.destination_id
             JOIN users u ON u.id=d.user_id AND u.disabled_at IS NULL
             LEFT JOIN alert_notifications n ON n.id=x.notification_id
             WHERE x.id=$1 AND x.locked_until=$2 AND d.status='active'
               AND (x.is_test OR (n.status<>'cancelled' AND n.created_at>=d.active_since
                 AND (cardinality(d.site_ids)=0 OR n.site_id=ANY(d.site_ids))
                 AND (cardinality(d.kinds)=0 OR n.kind=ANY(d.kinds))
                 AND n.transition=ANY(d.transitions) AND EXISTS (
                 SELECT 1 FROM site_memberships m WHERE m.site_id=n.site_id
                   AND m.user_id=d.user_id AND m.role IN ('owner','admin'))))",
        )
        .bind(id)
        .bind(lease)
        .fetch_optional(pool)
        .await?;
        let generation = target.as_ref().map(|t| (t.2, t.3));
        let attempts = attempts + 1;
        let max = if is_test { 1 } else { MAX_ATTEMPTS };
        let (outcome, secrets) = match target {
            None => (
                Outcome::Fail {
                    error: "the destination is disabled or no longer allowed for this site".into(),
                    revoked: false,
                },
                None,
            ),
            Some((kind, sealed, version, _)) => {
                let kind = DestinationKind::parse(&kind).expect("checked kind");
                match sealed.as_deref().map(|s| open(identity_secret, s)) {
                    Some(Ok(credential)) => {
                        let secret = signing_secret(identity_secret, destination, version);
                        let outcome =
                            match render(kind, &credential, &payload, id, Some(&secret), now) {
                                Ok(request) => classify(transport.post(request).await, attempts),
                                Err(error) => Outcome::Fail {
                                    error,
                                    revoked: false,
                                },
                            };
                        (outcome, Some(credential))
                    }
                    _ => (
                        Outcome::Fail {
                            error: "the destination's credential is unavailable".into(),
                            revoked: false,
                        },
                        None,
                    ),
                }
            }
        };
        let redacted = |error: &str| match &secrets {
            Some(credential) => redact(error, &credential.secrets()),
            None => redact(error, &[]),
        };
        // Never lock across HTTP. Match the account routes' destination-first lock order,
        // then fence both writes against reclaimed leases and configuration changes.
        let mut tx = pool.begin().await?;
        let current: Option<(i32, DateTime<Utc>, String)> = sqlx::query_as(
            "SELECT signing_version,active_since,status FROM alert_destinations WHERE id=$1 FOR UPDATE",
        ).bind(destination).fetch_optional(&mut *tx).await?;
        let owned = sqlx::query("SELECT id FROM alert_destination_deliveries WHERE id=$1 AND status='delivering' AND locked_until=$2 FOR UPDATE")
            .bind(id).bind(lease).fetch_optional(&mut *tx).await?;
        if owned.is_none() {
            tx.rollback().await?;
            continue;
        }
        if generation.is_some_and(|expected| {
            !current.is_some_and(|(version, since, status)| {
                // A retry writes only the leased queue row. Its next attempt will
                // load the new signing key; never apply stale destination updates.
                let retry = matches!(outcome, Outcome::Retry { .. }) && attempts < max;
                status == "active" && since == expected.1 && (version == expected.0 || retry)
            })
        }) {
            sqlx::query("UPDATE alert_destination_deliveries SET status='cancelled',locked_until=NULL,last_error='Destination changed' WHERE id=$1")
                .bind(id).execute(&mut *tx).await?;
            tx.commit().await?;
            summary.cancelled += 1;
            continue;
        }
        match outcome {
            Outcome::Delivered => {
                summary.delivered += 1;
                sqlx::query(
                    "UPDATE alert_destination_deliveries SET status='delivered',attempts=$2,
                       delivered_at=$3,locked_until=NULL,last_error=NULL WHERE id=$1 AND locked_until=$4",
                )
                .bind(id)
                .bind(attempts)
                .bind(now)
                .bind(lease)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE alert_destinations SET consecutive_failures=CASE WHEN $3 THEN consecutive_failures ELSE 0 END,last_delivered_at=$2,
                       last_error=NULL WHERE id=$1",
                )
                .bind(destination)
                .bind(now)
                .bind(is_test)
                .execute(&mut *tx)
                .await?;
            }
            Outcome::Retry { after, error } if attempts < max => {
                summary.retried += 1;
                sqlx::query(
                    "UPDATE alert_destination_deliveries SET status='pending',attempts=$2,last_error=$3,
                       next_attempt_at=$4,locked_until=NULL WHERE id=$1 AND locked_until=$5",
                )
                .bind(id)
                .bind(attempts)
                .bind(redacted(&error))
                // Retry-After runs from the response, not the pre-request lease claim.
                .bind(now + Duration::milliseconds(attempt_started.elapsed().as_millis() as i64) + after)
                .bind(lease)
                .execute(&mut *tx)
                .await?;
            }
            // Nothing was sent: the destination was disabled, revoked or lost its permission.
            Outcome::Fail { error, .. } if secrets.is_none() => {
                summary.cancelled += 1;
                sqlx::query(
                    "UPDATE alert_destination_deliveries SET status='cancelled',last_error=$2,
                       locked_until=NULL WHERE id=$1 AND locked_until=$3",
                )
                .bind(id)
                .bind(redacted(&error))
                .bind(lease)
                .execute(&mut *tx)
                .await?;
            }
            other => {
                let (error, revoked) = match other {
                    Outcome::Retry { error, .. } => (error, false),
                    Outcome::Fail { error, revoked } => (error, revoked),
                    Outcome::Delivered => unreachable!(),
                };
                let error = redacted(&error);
                summary.failed += 1;
                sqlx::query(
                    "UPDATE alert_destination_deliveries SET status='failed',attempts=$2,last_error=$3,
                       locked_until=NULL WHERE id=$1 AND locked_until=$4",
                )
                .bind(id)
                .bind(attempts)
                .bind(&error)
                .bind(lease)
                .execute(&mut *tx)
                .await?;
                // A rejected credential, or repeated failures, disable the destination until
                // its owner fixes and re-enables it. Test deliveries only report.
                sqlx::query(
                    "UPDATE alert_destinations SET
                       consecutive_failures=consecutive_failures+CASE WHEN $3 THEN 0 ELSE 1 END,
                       last_error=$2,
                       status=CASE WHEN status='active' AND NOT $3 AND ($4 OR consecutive_failures+1>=$5)
                         THEN 'disabled' ELSE status END,
                       updated_at=now()
                     WHERE id=$1",
                )
                .bind(destination)
                .bind(&error)
                .bind(is_test)
                .bind(revoked)
                .bind(MAX_CONSECUTIVE_FAILURES)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE alert_destination_deliveries SET status='cancelled',locked_until=NULL,
                       last_error='Destination disabled'
                     WHERE destination_id=$1 AND status='pending' AND NOT is_test
                       AND EXISTS (SELECT 1 FROM alert_destinations d WHERE d.id=$1 AND d.status<>'active')",
                )
                .bind(destination)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slack_url() -> String {
        format!(
            "https://hooks.slack.com/services/T{}/B{}/{}",
            Uuid::new_v4().simple().to_string()[..8].to_uppercase(),
            Uuid::new_v4().simple().to_string()[..8].to_uppercase(),
            Uuid::new_v4().simple()
        )
    }

    fn bot_token() -> String {
        format!(
            "{}:{}",
            100_000 + Uuid::new_v4().as_u128() % 900_000,
            Uuid::new_v4().simple()
        )
    }

    #[test]
    fn validates_each_service_and_hides_secrets_in_hints() {
        let url = slack_url();
        let (credential, hint) = validate(DestinationKind::Slack, Some(&url), None, None).unwrap();
        assert_eq!(credential.url.as_deref(), Some(url.as_str()));
        assert!(!hint.contains("services"));
        for bad in [
            url.replace("hooks.slack.com", "hooks.slack.com.evil.example"),
            url.replace("https", "http"),
            format!("{url}?x=1"),
            url.replace("hooks.slack.com", "hooks.slack.com:8443"),
            "https://hooks.slack.com/services/".into(),
        ] {
            assert!(
                validate(DestinationKind::Slack, Some(&bad), None, None).is_err(),
                "{bad}"
            );
        }
        let token = Uuid::new_v4().simple().to_string();
        let discord = format!("https://discord.com/api/webhooks/1234567890/{token}");
        let (_, hint) = validate(DestinationKind::Discord, Some(&discord), None, None).unwrap();
        assert!(!hint.contains(&token));
        assert!(validate(DestinationKind::Discord, Some(&url), None, None).is_err());
        assert!(validate(
            DestinationKind::Discord,
            Some(&discord.replace("1234567890", "abc")),
            None,
            None
        )
        .is_err());
        let bot = bot_token();
        let (_, hint) =
            validate(DestinationKind::Telegram, None, Some(&bot), Some("-100123")).unwrap();
        assert!(!hint.contains(bot.split_once(':').unwrap().1));
        assert!(validate(
            DestinationKind::Telegram,
            None,
            Some(&bot),
            Some("@channel_name")
        )
        .is_ok());
        for (token, chat) in [
            ("nope", "1"),
            (bot.as_str(), "a b"),
            (bot.as_str(), "@ab"),
            (bot.as_str(), ""),
        ] {
            assert!(validate(DestinationKind::Telegram, None, Some(token), Some(chat)).is_err());
        }
        assert!(validate(DestinationKind::Telegram, Some(&url), Some(&bot), Some("1")).is_err());
        let hook = format!("https://hooks.example.com/in/{token}");
        let (_, hint) = validate(DestinationKind::Webhook, Some(&hook), None, None).unwrap();
        assert_eq!(hint, "https://hooks.example.com/…");
        let labels = ("a".repeat(60) + ".").repeat(4);
        let long = format!("https://{labels}example.com/private");
        let (_, hint) = validate(DestinationKind::Webhook, Some(&long), None, None).unwrap();
        assert!(hint.chars().count() <= 200);
        assert!(!hint.contains("private"));
        for bad in [
            "https://127.0.0.1/x",
            "https://10.1.2.3/x",
            "https://[::1]/x",
            "https://localhost/x",
            "http://hooks.example.com/x",
            "https://user:pass@hooks.example.com/x",
        ] {
            assert!(
                validate(DestinationKind::Webhook, Some(bad), None, None).is_err(),
                "{bad}"
            );
        }
        assert!(validate(DestinationKind::Webhook, Some(&hook), Some(&bot), None).is_err());
    }

    #[test]
    fn filters_match_sites_kinds_and_transitions() {
        let site = Uuid::new_v4();
        let all = Filter {
            transitions: vec!["triggered".into(), "recovered".into()],
            ..Default::default()
        };
        assert!(all.matches(site, "trafficDrop", "recovered"));
        let narrow = Filter {
            sites: vec![site],
            kinds: vec!["trafficDrop".into()],
            transitions: vec!["triggered".into()],
        };
        assert!(narrow.matches(site, "trafficDrop", "triggered"));
        assert!(!narrow.matches(Uuid::new_v4(), "trafficDrop", "triggered"));
        assert!(!narrow.matches(site, "botSpike", "triggered"));
        assert!(!narrow.matches(site, "trafficDrop", "recovered"));
    }

    #[test]
    fn credentials_are_sealed_and_signing_secrets_rotate() {
        let identity = Uuid::new_v4().simple().to_string().into_bytes();
        let credential = Credential {
            url: Some(slack_url()),
            bot_token: None,
            chat_id: None,
        };
        let sealed = seal(&identity, &credential).unwrap();
        assert!(!sealed.contains("slack"));
        assert_eq!(open(&identity, &sealed).unwrap(), credential);
        assert!(open(b"another-identity-secret-value", &sealed).is_err());
        let id = Uuid::new_v4();
        assert_ne!(
            signing_secret(&identity, id, 1),
            signing_secret(&identity, id, 2)
        );
        assert_ne!(
            signing_secret(&identity, id, 1),
            crate::webhooks::signing_secret(&identity, id)
        );
    }

    #[test]
    fn redaction_removes_credentials_and_token_like_runs() {
        let bot = bot_token();
        let credential = Credential {
            url: None,
            bot_token: Some(bot.clone()),
            chat_id: Some("1".into()),
        };
        let message = format!(
            "error sending request for url (https://api.telegram.org/bot{bot}/sendMessage)"
        );
        let clean = redact(&message, &credential.secrets());
        assert!(!clean.contains(&bot), "{clean}");
        assert!(!clean.contains(bot.split_once(':').unwrap().1), "{clean}");
        let url = slack_url();
        let credential = Credential {
            url: Some(url.clone()),
            bot_token: None,
            chat_id: None,
        };
        let clean = redact(&format!("posting to {url} failed"), &credential.secrets());
        assert!(!clean.contains(&url) && clean.contains("failed"), "{clean}");
        // Unknown tokens are caught by shape, ordinary words are kept.
        let stray = Uuid::new_v4().simple().to_string();
        assert_eq!(
            redact(&format!("bad {stray} here"), &[]),
            "bad [redacted] here"
        );
        assert_eq!(
            redact("destination returned HTTP 503", &[]),
            "destination returned HTTP 503"
        );
    }

    #[test]
    fn renders_safe_chat_messages_and_signed_webhooks() {
        let payload = json!({
            "type": "slimlytics.alert", "transition": "triggered",
            "site": {"name": "<!channel> & @everyone", "domain": "fixture.example.test"},
            "title": "Traffic down 90%",
        });
        let delivery = Uuid::new_v4();
        let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap();
        let slack = Credential {
            url: Some(slack_url()),
            bot_token: None,
            chat_id: None,
        };
        let request = render(
            DestinationKind::Slack,
            &slack,
            &payload,
            delivery,
            None,
            now,
        )
        .unwrap();
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(
            body["text"],
            "[Slimlytics] Alert · &lt;!channel&gt; &amp; @everyone (fixture.example.test): Traffic down 90%"
        );
        let request = render(
            DestinationKind::Discord,
            &slack,
            &payload,
            delivery,
            None,
            now,
        )
        .unwrap();
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["allowed_mentions"], json!({"parse": []}));
        let bot = bot_token();
        let telegram = Credential {
            url: None,
            bot_token: Some(bot.clone()),
            chat_id: Some("-42".into()),
        };
        let request = render(
            DestinationKind::Telegram,
            &telegram,
            &payload,
            delivery,
            None,
            now,
        )
        .unwrap();
        assert_eq!(
            request.url,
            format!("https://api.telegram.org/bot{bot}/sendMessage")
        );
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["chat_id"], "-42");
        assert!(body.get("parse_mode").is_none());
        let hook = Credential {
            url: Some("https://hooks.example.com/x".into()),
            bot_token: None,
            chat_id: None,
        };
        let secret = Uuid::new_v4().simple().to_string();
        let request = render(
            DestinationKind::Webhook,
            &hook,
            &payload,
            delivery,
            Some(&secret),
            now,
        )
        .unwrap();
        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(k, _)| k == name)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(header("x-slimlytics-timestamp"), "1800000000");
        assert_eq!(
            header("x-slimlytics-signature"),
            sign(&secret, 1_800_000_000, &request.body)
        );
        assert_ne!(
            header("x-slimlytics-signature"),
            sign(&secret, 1_800_000_001, &request.body)
        );
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["deliveryId"], json!(delivery));
        assert!(render(
            DestinationKind::Webhook,
            &hook,
            &payload,
            delivery,
            None,
            now
        )
        .is_err());
        let recovered = json!({"transition": "recovered", "title": "Back"});
        assert_eq!(message_text(&recovered), "[Slimlytics] Recovered: Back");
    }

    #[test]
    fn classification_handles_success_rate_limits_and_failures() {
        let response = |status, retry_after: Option<u64>, body: &str| {
            Ok(OutboundResponse {
                status,
                retry_after,
                body: body.into(),
            })
        };
        assert_eq!(classify(response(204, None, ""), 1), Outcome::Delivered);
        match classify(response(429, Some(30), ""), 1) {
            Outcome::Retry { after, .. } => assert_eq!(after, Duration::seconds(30)),
            other => panic!("{other:?}"),
        }
        // Telegram and Discord put the delay in the body.
        match classify(
            response(429, None, r#"{"ok":false,"parameters":{"retry_after":7}}"#),
            1,
        ) {
            Outcome::Retry { after, .. } => assert_eq!(after, Duration::seconds(7)),
            other => panic!("{other:?}"),
        }
        match classify(response(429, None, r#"{"retry_after":1.2}"#), 1) {
            Outcome::Retry { after, .. } => assert_eq!(after, Duration::seconds(2)),
            other => panic!("{other:?}"),
        }
        // Absurd delays are capped; missing ones fall back to backoff.
        match classify(response(429, Some(999_999), ""), 1) {
            Outcome::Retry { after, .. } => assert_eq!(after, Duration::hours(1)),
            other => panic!("{other:?}"),
        }
        match classify(response(429, None, ""), 2) {
            Outcome::Retry { after, .. } => assert_eq!(after, Duration::minutes(4)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            classify(response(503, None, ""), 1),
            Outcome::Retry { .. }
        ));
        assert!(matches!(
            classify(Err("timeout".into()), 1),
            Outcome::Retry { .. }
        ));
        assert!(matches!(
            classify(response(404, None, ""), 1),
            Outcome::Fail { revoked: true, .. }
        ));
        assert!(matches!(
            classify(response(400, None, ""), 1),
            Outcome::Fail { revoked: false, .. }
        ));
        let total: i64 = (1..MAX_ATTEMPTS).map(|n| backoff(n).num_minutes()).sum();
        assert!(
            total < 6 * 60,
            "retries are bounded to a few hours: {total}"
        );
    }
}
