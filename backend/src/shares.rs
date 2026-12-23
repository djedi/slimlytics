//! Revocable read-only share links (#147): public stats pages, client links and embedded charts.
//! Pure rules live here: which metrics a link may expose, input validation, token generation,
//! password unlock tokens, the fixed date range, and the allowlisted public payload.
//! Database access and routes live in `app/shares.rs`; see docs/SHARING.md.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hmac::{Hmac, KeyInit, Mac};
use rand::{rand_core::UnwrapErr, rngs::SysRng, Rng};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Everything an owner may choose to publish, in display order. Anything else (visitor lists,
/// timelines, custom event names or properties, goals, exports, the live stream, keys) can
/// never be selected, so it can never be served through a link.
pub const METRICS: &[&str] = &[
    "visitors",
    "pageViews",
    "sessions",
    "bounceRate",
    "avgDuration",
    "trend",
    "pages",
    "referrers",
    "countries",
    "devices",
    "campaigns",
];
/// Metrics that are dimension reports, served as their top rows only.
pub const REPORTS: &[&str] = &["pages", "referrers", "countries", "devices", "campaigns"];
/// `badge` links serve only an SVG milestone badge (see `crate::badges`), never the JSON view.
pub const KINDS: &[&str] = &["public", "client", "embed", "badge"];
pub const REPORT_ROWS: i64 = 10;
pub const MAX_RANGE_DAYS: i32 = 365;
pub const MAX_LABEL: usize = 80;
pub const MIN_PASSWORD: usize = 8;
pub const MAX_PASSWORD: usize = 200;
/// Links can expire at most two years ahead; leave the expiry empty for no expiry.
pub const MAX_EXPIRY_DAYS: i64 = 730;
/// How long an unlocked password-protected link stays unlocked in one browser.
pub const UNLOCK_TTL_SECONDS: i64 = 12 * 3600;
/// Server-side cache lifetime for one link's computed payload.
pub const CACHE_SECONDS: u64 = 60;

/// A validated create or update request.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareSettings {
    pub kind: String,
    pub label: String,
    pub metrics: Vec<String>,
    pub range_days: i32,
    pub expires_at: Option<DateTime<Utc>>,
    pub attribution: bool,
}

pub fn validate_kind(kind: &str) -> Result<String, String> {
    if KINDS.contains(&kind) {
        Ok(kind.to_owned())
    } else {
        Err("kind must be public, client, embed or badge".into())
    }
}

pub fn clean_label(label: Option<&str>, kind: &str) -> Result<String, String> {
    let label = label.map(str::trim).unwrap_or_default();
    if label.is_empty() {
        return Ok(match kind {
            "client" => "Client link",
            "embed" => "Embedded chart",
            _ => "Public dashboard",
        }
        .into());
    }
    if label.chars().count() > MAX_LABEL || label.chars().any(char::is_control) {
        return Err(format!("label must be at most {MAX_LABEL} characters"));
    }
    Ok(label.to_owned())
}

/// Deduplicates and orders the metrics; unknown or private names are rejected outright rather
/// than silently dropped, so an owner never believes a field is shared when it is not.
pub fn clean_metrics(metrics: &[String]) -> Result<Vec<String>, String> {
    if metrics.is_empty() {
        return Err("choose at least one metric".into());
    }
    if let Some(bad) = metrics.iter().find(|m| !METRICS.contains(&m.as_str())) {
        return Err(format!("{bad} cannot be shared"));
    }
    Ok(METRICS
        .iter()
        .filter(|known| metrics.iter().any(|m| m == *known))
        .map(|m| (*m).to_owned())
        .collect())
}

pub fn validate_range_days(days: i32) -> Result<i32, String> {
    if (1..=MAX_RANGE_DAYS).contains(&days) {
        Ok(days)
    } else {
        Err(format!("rangeDays must be 1-{MAX_RANGE_DAYS}"))
    }
}

pub fn validate_password(password: &str) -> Result<(), String> {
    let length = password.chars().count();
    if (MIN_PASSWORD..=MAX_PASSWORD).contains(&length) {
        Ok(())
    } else {
        Err(format!(
            "password must be {MIN_PASSWORD}-{MAX_PASSWORD} characters"
        ))
    }
}

pub fn validate_expiry(
    expires_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, String> {
    match expires_at {
        None => Ok(None),
        Some(at) if at <= now => Err("expiresAt must be in the future".into()),
        Some(at) if at > now + Duration::days(MAX_EXPIRY_DAYS) => {
            Err(format!("expiresAt must be within {MAX_EXPIRY_DAYS} days"))
        }
        Some(at) => Ok(Some(at)),
    }
}

/// An unguessable link token (256 random bits). Only its SHA-256 hash is stored.
pub fn generate_token() -> String {
    let mut bytes = [0_u8; 32];
    UnwrapErr(SysRng).fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Whether a path segment could be a token at all, so junk never reaches the database.
pub fn token_shape_ok(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Last four characters, so owners can tell links apart without the token being stored.
pub fn token_hint(token: &str) -> String {
    let start = token.len().saturating_sub(4);
    format!("…{}", &token[start..])
}

fn unlock_mac(secret: &[u8], link: Uuid, password_hash: &str, expires: i64) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(format!("slimlytics-share-unlock:{link}:{expires}:{password_hash}").as_bytes());
    mac
}

/// A short-lived proof that this browser entered the link's password. It is bound to the link
/// and to the current password hash, so changing the password or revoking the link (which the
/// route checks first) invalidates every unlock.
pub fn issue_unlock(secret: &[u8], link: Uuid, password_hash: &str, now: DateTime<Utc>) -> String {
    let expires = now.timestamp() + UNLOCK_TTL_SECONDS;
    let tag = unlock_mac(secret, link, password_hash, expires)
        .finalize()
        .into_bytes();
    format!("{expires}.{}", URL_SAFE_NO_PAD.encode(tag))
}

pub fn verify_unlock(
    secret: &[u8],
    link: Uuid,
    password_hash: &str,
    token: &str,
    now: DateTime<Utc>,
) -> bool {
    let Some((expires, tag)) = token.split_once('.') else {
        return false;
    };
    let (Ok(expires), Ok(tag)) = (expires.parse::<i64>(), URL_SAFE_NO_PAD.decode(tag)) else {
        return false;
    };
    expires > now.timestamp()
        && unlock_mac(secret, link, password_hash, expires)
            .verify_slice(&tag)
            .is_ok()
}

/// The inclusive local dates a link shows: the last `days` days ending today.
pub fn share_range(days: i32, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    (today - Duration::days(i64::from(days.max(1)) - 1), today)
}

fn metric_value(value: &Value) -> Value {
    json!({
        "current": value.get("current").cloned().unwrap_or(json!(0)),
        "previous": value.get("previous").cloned().unwrap_or(json!(0)),
        // The private overview's `Metric` serializes `change_percent`.
        "changePercent": value
            .get("change_percent")
            .or_else(|| value.get("changePercent"))
            .cloned()
            .unwrap_or(Value::Null),
    })
}

fn pick(row: &Value, fields: &[&str]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|f| ((*f).to_owned(), row.get(*f).cloned().unwrap_or(Value::Null)))
            .collect(),
    )
}

/// Builds the public payload from an overview and report rows using an explicit allowlist, so
/// a field added to the private overview later can never leak through a share link.
pub fn public_payload(metrics: &[String], overview: &Value, reports: &Map<String, Value>) -> Value {
    let has = |name: &str| metrics.iter().any(|m| m == name);
    let mut stats = Map::new();
    for (name, source) in [
        ("visitors", "visitors"),
        ("pageViews", "views"),
        ("sessions", "sessions"),
    ] {
        if has(name) {
            stats.insert(name.into(), metric_value(&overview[source]));
        }
    }
    if has("bounceRate") {
        stats.insert("bounceRate".into(), overview["bounceRate"].clone());
    }
    if has("avgDuration") {
        stats.insert("avgDuration".into(), overview["avgDurationSeconds"].clone());
    }
    let mut payload = Map::new();
    payload.insert("stats".into(), Value::Object(stats));
    if has("trend") {
        let points = overview["trend"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| pick(row, &["date", "visitors", "pageViews"]))
                    .collect()
            })
            .unwrap_or_default();
        payload.insert("trend".into(), Value::Array(points));
    }
    let mut tables = Map::new();
    for name in REPORTS.iter().filter(|name| has(name)) {
        let rows = reports
            .get(*name)
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .take(REPORT_ROWS as usize)
                    .map(|row| pick(row, &["value", "views", "visitors"]))
                    .collect()
            })
            .unwrap_or_default();
        tables.insert((*name).to_owned(), Value::Array(rows));
    }
    payload.insert("reports".into(), Value::Object(tables));
    Value::Object(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn kinds_and_labels_are_validated() {
        assert_eq!(validate_kind("embed").unwrap(), "embed");
        assert!(validate_kind("admin").is_err());
        assert_eq!(validate_kind("badge").unwrap(), "badge");
        assert_eq!(clean_label(None, "client").unwrap(), "Client link");
        assert_eq!(
            clean_label(Some("  Q4 board  "), "public").unwrap(),
            "Q4 board"
        );
        assert!(clean_label(Some(&"x".repeat(MAX_LABEL + 1)), "public").is_err());
        assert!(clean_label(Some("tab\tname"), "public").is_err());
    }

    #[test]
    fn metrics_are_deduplicated_ordered_and_private_fields_denied() {
        assert_eq!(
            clean_metrics(&strings(&["pages", "visitors", "pages"])).unwrap(),
            strings(&["visitors", "pages"])
        );
        assert!(clean_metrics(&[]).is_err());
        for private in [
            "visitorsList",
            "events",
            "export",
            "stream",
            "goals",
            "writeKey",
            "currentOnline",
            "cities",
        ] {
            assert!(
                clean_metrics(&strings(&["visitors", private])).is_err(),
                "{private} must not be shareable"
            );
        }
    }

    #[test]
    fn range_password_and_expiry_bounds() {
        assert!(validate_range_days(0).is_err());
        assert!(validate_range_days(MAX_RANGE_DAYS + 1).is_err());
        assert_eq!(validate_range_days(28).unwrap(), 28);
        assert!(validate_password("short").is_err());
        assert!(validate_password(&"p".repeat(MAX_PASSWORD + 1)).is_err());
        assert!(validate_password(&generate_token()).is_ok());
        let now = Utc::now();
        assert_eq!(validate_expiry(None, now).unwrap(), None);
        assert!(validate_expiry(Some(now - Duration::minutes(1)), now).is_err());
        assert!(validate_expiry(Some(now + Duration::days(MAX_EXPIRY_DAYS + 1)), now).is_err());
        let ok = now + Duration::days(7);
        assert_eq!(validate_expiry(Some(ok), now).unwrap(), Some(ok));
    }

    #[test]
    fn tokens_are_random_hashed_and_shape_checked() {
        let a = generate_token();
        let b = generate_token();
        assert_ne!(a, b);
        assert!(token_shape_ok(&a));
        assert!(!token_shape_ok("../../etc"));
        assert!(!token_shape_ok(&a[..20]));
        assert_eq!(hash_token(&a), hash_token(&a));
        assert_ne!(hash_token(&a), hash_token(&b));
        assert_eq!(hash_token(&a).len(), 32);
        assert_eq!(token_hint(&a), format!("…{}", &a[a.len() - 4..]));
    }

    #[test]
    fn unlock_tokens_are_bound_to_link_password_and_time() {
        let secret = generate_token().into_bytes();
        let link = Uuid::new_v4();
        let now = Utc::now();
        let unlock = issue_unlock(&secret, link, "hash-a", now);
        assert!(verify_unlock(&secret, link, "hash-a", &unlock, now));
        assert!(!verify_unlock(
            &secret,
            Uuid::new_v4(),
            "hash-a",
            &unlock,
            now
        ));
        assert!(
            !verify_unlock(&secret, link, "hash-b", &unlock, now),
            "password change"
        );
        assert!(!verify_unlock(b"other", link, "hash-a", &unlock, now));
        assert!(!verify_unlock(
            &secret,
            link,
            "hash-a",
            &unlock,
            now + Duration::seconds(UNLOCK_TTL_SECONDS + 1)
        ));
        assert!(!verify_unlock(&secret, link, "hash-a", "garbage", now));
        let (exp, mac) = unlock.split_once('.').unwrap();
        let later = format!("{}.{mac}", exp.parse::<i64>().unwrap() + 3600);
        assert!(
            !verify_unlock(&secret, link, "hash-a", &later, now),
            "expiry is signed"
        );
    }

    #[test]
    fn range_ends_today() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        assert_eq!(share_range(1, today), (today, today));
        assert_eq!(
            share_range(28, today),
            (NaiveDate::from_ymd_opt(2026, 2, 11).unwrap(), today)
        );
    }

    #[test]
    fn payload_only_contains_selected_allowlisted_fields() {
        let overview = json!({
            "views": {"current": 10, "previous": 5, "changePercent": 100.0},
            "visitors": {"current": 4, "previous": 2, "changePercent": 100.0},
            "sessions": {"current": 6, "previous": 3, "change_percent": 100.0},
            "events": {"current": 99, "previous": 1, "changePercent": 9800.0},
            "currentOnline": 3,
            "bounceRate": 50.0,
            "avgDurationSeconds": 30.0,
            "trend": [{"date": "2026-03-10", "visitors": 4, "pageViews": 10, "secret": 1}],
            "hourly": [{"hour": 1}],
            "writeKey": "never",
        });
        let mut reports = Map::new();
        reports.insert(
            "pages".into(),
            json!([{"value": "/", "views": 10, "visitors": 4, "visitorId": "x"}]),
        );
        reports.insert(
            "referrers".into(),
            json!([{"value": "a", "views": 1, "visitors": 1}]),
        );

        let all = public_payload(&strings(METRICS), &overview, &reports);
        let text = all.to_string();
        for leaked in [
            "currentOnline",
            "events",
            "hourly",
            "writeKey",
            "never",
            "secret",
            "visitorId",
            "9800",
        ] {
            assert!(!text.contains(leaked), "{leaked} leaked: {text}");
        }
        assert_eq!(all["stats"]["pageViews"]["current"], 10);
        assert_eq!(all["stats"]["avgDuration"], 30.0);
        assert_eq!(all["stats"]["sessions"]["changePercent"], 100.0);
        assert_eq!(
            all["trend"][0],
            json!({"date": "2026-03-10", "visitors": 4, "pageViews": 10})
        );
        assert_eq!(
            all["reports"]["pages"][0],
            json!({"value": "/", "views": 10, "visitors": 4})
        );

        let narrow = public_payload(&strings(&["visitors", "referrers"]), &overview, &reports);
        assert_eq!(
            narrow["stats"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["visitors"]
        );
        assert!(narrow.get("trend").is_none());
        assert_eq!(
            narrow["reports"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["referrers"]
        );
    }
}
