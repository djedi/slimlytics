//! First-party revenue attribution: validation for the authenticated conversion webhook,
//! site-scoped customer pseudonyms and the channel taxonomy shared with AI visibility.
//!
//! Attribution is opt-in per site. When enabled, the webhook's client IP and User-Agent are
//! used only transiently to derive the same rotating, site-keyed visitor ID the trackers use,
//! so a conversion can be joined to that visitor's session on the same site and day. Nothing
//! links visitors across sites, and the raw IP, User-Agent and customer ID are never stored.

use crate::traffic::referral_source;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use sha2::Sha256;
use std::net::IpAddr;

/// Channel recorded when a conversion cannot be joined to a session.
pub const UNKNOWN_CHANNEL: &str = "unknown";
/// Every channel the report lists, in display order.
pub const CHANNELS: &[&str] = &["ai", "search", "direct", "other", UNKNOWN_CHANNEL];
const MAX_AMOUNT: f64 = 1_000_000_000_000.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionInput {
    pub idempotency_key: String,
    /// `conversion` (default) or `refund`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub event_name: Option<String>,
    pub amount: f64,
    pub currency: String,
    pub occurred_at: Option<DateTime<Utc>>,
    /// The site's own customer identifier; hashed with a site-scoped key before storage.
    pub customer_id: Option<String>,
    /// The visitor's IP and User-Agent from the original request, used only for attribution.
    pub client_ip: Option<String>,
    pub user_agent: Option<String>,
    /// For refunds, the idempotency key of the conversion being refunded.
    pub refund_of: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedConversion {
    pub idempotency_key: String,
    pub kind: &'static str,
    pub event_name: String,
    pub amount: f64,
    pub currency: String,
    pub occurred_at: DateTime<Utc>,
    pub customer_id: Option<String>,
    pub client: Option<(IpAddr, String)>,
    pub refund_of: Option<String>,
}

fn valid_key(value: &str) -> bool {
    (8..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

pub fn validate_conversion(
    input: ConversionInput,
    now: DateTime<Utc>,
) -> Result<ValidatedConversion, &'static str> {
    if !valid_key(&input.idempotency_key) {
        return Err("idempotencyKey must be 8-128 letters, digits, '-', '_', '.' or ':'");
    }
    let kind = match input.kind.as_deref().unwrap_or("conversion") {
        "conversion" => "conversion",
        "refund" => "refund",
        _ => return Err("type must be conversion or refund"),
    };
    let event_name = input.event_name.unwrap_or_else(|| "purchase".into());
    if !crate::server_ingest::valid_server_event_name(&event_name) || event_name == "pageview" {
        return Err("invalid eventName");
    }
    if !input.amount.is_finite() || input.amount < 0.0 || input.amount > MAX_AMOUNT {
        return Err("amount must be between 0 and 1000000000000");
    }
    let currency = input.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("currency must be a three-letter ISO 4217 code");
    }
    let occurred_at = input.occurred_at.unwrap_or(now);
    let age = now - occurred_at;
    // Refunds can arrive long after the sale; conversions match the ingestion window.
    let max_days = if kind == "refund" { 400 } else { 7 };
    if age > chrono::Duration::days(max_days) || age < -chrono::Duration::minutes(5) {
        return Err("occurredAt outside accepted window");
    }
    let customer_id = input
        .customer_id
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if customer_id.as_ref().is_some_and(|value| value.len() > 256) {
        return Err("customerId must be at most 256 characters");
    }
    let client = match (input.client_ip, input.user_agent) {
        (None, None) => None,
        (Some(ip), Some(ua)) => {
            let ip = ip.parse::<IpAddr>().map_err(|_| "invalid clientIp")?;
            if ua.is_empty() || ua.len() > 1024 {
                return Err("invalid userAgent");
            }
            Some((ip, ua))
        }
        _ => return Err("clientIp and userAgent must be sent together"),
    };
    if kind == "conversion" && input.refund_of.is_some() {
        return Err("refundOf applies only to refunds");
    }
    if kind == "refund" && !input.refund_of.as_deref().is_some_and(valid_key) {
        return Err("refunds need refundOf, the idempotencyKey of the refunded conversion");
    }
    Ok(ValidatedConversion {
        idempotency_key: input.idempotency_key,
        kind,
        event_name,
        amount: input.amount,
        currency,
        occurred_at,
        customer_id,
        client,
        refund_of: input.refund_of,
    })
}

/// A pseudonym for the site's customer ID. Keyed by site so the same customer on two sites
/// yields unrelated values.
pub fn customer_hash(secret: &[u8], site: &str, customer_id: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(format!("slimlytics-customer:{site}:{customer_id}").as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The channel of a session from its landing page view, using AI visibility's taxonomy.
pub fn channel(referrer_host: Option<&str>, utm_source: Option<&str>) -> &'static str {
    referral_source(referrer_host, utm_source).kind.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn input() -> ConversionInput {
        ConversionInput {
            idempotency_key: "order:1001".into(),
            kind: None,
            event_name: None,
            amount: 49.5,
            currency: "usd".into(),
            occurred_at: None,
            customer_id: Some(" cus_1 ".into()),
            client_ip: Some("203.0.113.9".into()),
            user_agent: Some("Mozilla/5.0".into()),
            refund_of: None,
        }
    }

    #[test]
    fn accepts_a_conversion_with_defaults() {
        let now = Utc::now();
        let v = validate_conversion(input(), now).unwrap();
        assert_eq!(v.kind, "conversion");
        assert_eq!(v.event_name, "purchase");
        assert_eq!(v.currency, "USD");
        assert_eq!(v.occurred_at, now);
        assert_eq!(v.customer_id.as_deref(), Some("cus_1"));
        assert!(v.client.is_some());
    }

    #[test]
    fn accepts_old_refunds_but_not_old_conversions() {
        let now = Utc::now();
        let mut old = input();
        old.occurred_at = Some(now - Duration::days(30));
        assert!(validate_conversion(old, now).is_err());
        let mut refund = input();
        refund.kind = Some("refund".into());
        refund.refund_of = Some("order:1000".into());
        refund.occurred_at = Some(now - Duration::days(30));
        assert_eq!(validate_conversion(refund, now).unwrap().kind, "refund");
    }

    #[test]
    fn rejects_invalid_payloads() {
        let now = Utc::now();
        let cases: Vec<fn(&mut ConversionInput)> = vec![
            |i| i.idempotency_key = "short".into(),
            |i| i.idempotency_key = "has space 123".into(),
            |i| i.kind = Some("chargeback".into()),
            |i| i.event_name = Some("pageview".into()),
            |i| i.event_name = Some("bad name".into()),
            |i| i.amount = -1.0,
            |i| i.amount = f64::NAN,
            |i| i.amount = 2e12,
            |i| i.currency = "US".into(),
            |i| i.currency = "U$D".into(),
            |i| i.client_ip = Some("not-an-ip".into()),
            |i| i.user_agent = None,
            |i| i.customer_id = Some("x".repeat(257)),
            |i| i.refund_of = Some("order:1000".into()),
            |i| i.occurred_at = Some(Utc::now() + Duration::hours(1)),
            |i| i.kind = Some("refund".into()),
            |i| {
                i.kind = Some("refund".into());
                i.refund_of = Some("bad key".into());
            },
        ];
        for (n, mutate) in cases.into_iter().enumerate() {
            let mut i = input();
            mutate(&mut i);
            assert!(validate_conversion(i, now).is_err(), "case {n} accepted");
        }
    }

    #[test]
    fn customer_hash_is_site_scoped_and_hides_the_id() {
        let a = customer_hash(b"secret", "site-a", "cus_1");
        assert_eq!(a, customer_hash(b"secret", "site-a", "cus_1"));
        assert_ne!(a, customer_hash(b"secret", "site-b", "cus_1"));
        assert_eq!(a.len(), 64);
        assert!(!a.contains("cus_1"));
    }

    #[test]
    fn channels_follow_ai_visibility_taxonomy() {
        assert_eq!(channel(Some("chatgpt.com"), None), "ai");
        assert_eq!(channel(Some("www.google.com"), None), "search");
        assert_eq!(channel(None, None), "direct");
        assert_eq!(channel(Some("news.example"), None), "other");
    }
}
