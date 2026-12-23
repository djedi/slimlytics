//! Opt-in Lemon Squeezy adapter for the shared conversion pipeline (`crate::revenue`).
//!
//! A site owner creates a webhook in their own Lemon Squeezy store with a signing secret they
//! choose and pastes the same secret here. Slimlytics only *receives* signed webhooks: it never
//! holds a Lemon Squeezy API key, never calls Lemon Squeezy, and so can never change
//! subscriptions or charge customers.
//!
//! Lemon Squeezy reports refunds as the *cumulative* `refunded_amount` of an order or
//! subscription invoice. Each refund webhook is keyed by that cumulative total and mapped with
//! the cumulative amount; the receiver turns it into the not-yet-recorded difference
//! (`cumulative_to_delta`) so retries, repeated partial refunds and late deliveries count once.

use crate::revenue::ConversionInput;
use crate::stripe_revenue::{major_units, Mapped};
use chrono::{DateTime, Utc};
use serde_json::Value;

/// Webhook events to subscribe to.
pub const EVENTS: &[&str] = &[
    "order_created",
    "order_refunded",
    "subscription_payment_success",
    "subscription_payment_refunded",
];

/// The pipeline idempotency key for a Lemon Squeezy resource (`order` / `subscription-invoice`).
pub fn key(kind: &str, id: &str) -> String {
    format!("lemonsqueezy:{kind}:{id}")
}

/// Validates a pasted signing secret. Lemon Squeezy lets the merchant choose it; Slimlytics
/// requires 16–40 printable ASCII characters and refuses API keys (JWTs starting `eyJ`).
pub fn valid_signing_secret(secret: &str) -> bool {
    !secret.starts_with("eyJ")
        && (16..=40).contains(&secret.len())
        && secret.bytes().all(|b| b.is_ascii_graphic())
}

/// Verifies an `X-Signature` header: hex HMAC-SHA256 of the raw body keyed with the secret.
/// Lemon Squeezy signs no timestamp, so replays are absorbed by idempotency, not rejected.
pub fn verify_signature(body: &[u8], header: &str, secret: &str) -> bool {
    use hmac::{Hmac, KeyInit, Mac};
    let hex = header.trim();
    if hex.len() != 64 {
        return false;
    }
    let Some(expected) = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()
    else {
        return false;
    };
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key");
    mac.update(body);
    mac.verify_slice(&expected).is_ok()
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(v) if !v.is_empty() => Some(v.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn time(value: &Value) -> Option<DateTime<Utc>> {
    value
        .as_str()
        .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
        .and_then(|t| DateTime::from_timestamp_micros(t.timestamp_micros()))
}

/// Lemon Squeezy amounts are integers in the currency's lowest denomination.
fn minor(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

/// Maps a verified webhook. `meta.test_mode` must match the connection's mode, so a test-mode
/// store cannot write to a live connection or the reverse.
pub fn map_event(event: &Value, live_mode: bool) -> Mapped {
    let meta = &event["meta"];
    if meta["test_mode"].as_bool() != Some(!live_mode)
        || event["data"]["attributes"]
            .get("test_mode")
            .is_some_and(|mode| mode.as_bool() != Some(!live_mode))
    {
        return Mapped::Ignored("webhook mode does not match the connection");
    }
    let data = &event["data"];
    let attrs = &data["attributes"];
    let event_name = meta["event_name"].as_str().unwrap_or("");
    let resource = match (event_name, data["type"].as_str()) {
        ("order_created" | "order_refunded", Some("orders")) => "order",
        (
            "subscription_payment_success" | "subscription_payment_refunded",
            Some("subscription-invoices"),
        ) => "subscription-invoice",
        (
            "order_created"
            | "order_refunded"
            | "subscription_payment_success"
            | "subscription_payment_refunded",
            _,
        ) => return Mapped::Ignored("webhook data is not the expected resource"),
        _ => return Mapped::Ignored("webhook event is not used for revenue"),
    };
    // The first invoice of a subscription is also an order; count it once, as the order.
    if resource == "subscription-invoice" && attrs["billing_reason"].as_str() == Some("initial") {
        return Mapped::Ignored("initial subscription invoice is counted by its order");
    }
    let (Some(id), Some(currency)) = (text(&data["id"]), text(&attrs["currency"])) else {
        return Mapped::Ignored("webhook has no id or currency");
    };
    let currency = currency.to_ascii_uppercase();
    let sale_key = key(resource, &id);
    if event_name.ends_with("_refunded") {
        let Some(cumulative) = minor(&attrs["refunded_amount"]).filter(|a| *a > 0) else {
            return Mapped::Ignored("nothing has been refunded");
        };
        return Mapped::Refund(ConversionInput {
            idempotency_key: format!("{sale_key}:refunded:{cumulative}"),
            kind: Some("refund".into()),
            event_name: None,
            amount: major_units(cumulative, &currency),
            currency,
            // Match PostgreSQL precision whether recorded at once or held for the sale.
            occurred_at: time(&attrs["refunded_at"]).or_else(|| time(&attrs["updated_at"])),
            customer_id: None,
            client_ip: None,
            user_agent: None,
            refund_of: Some(sale_key),
        });
    }
    // A sale delivered after a refund still reports status "refunded"; the sale happened.
    if !matches!(
        attrs["status"].as_str(),
        Some("paid" | "refunded" | "partial_refund")
    ) {
        return Mapped::Ignored("payment is not paid");
    }
    let Some(amount) = minor(&attrs["total"]).filter(|a| *a > 0) else {
        return Mapped::Ignored("payment charged nothing");
    };
    let (client_ip, user_agent) = crate::paddle_revenue::hints(&meta["custom_data"]);
    Mapped::Sale(ConversionInput {
        idempotency_key: sale_key,
        kind: None,
        event_name: Some(
            if resource == "order" {
                "purchase"
            } else {
                "subscription_payment"
            }
            .into(),
        ),
        amount: major_units(amount, &currency),
        currency,
        occurred_at: time(&attrs["created_at"]),
        customer_id: text(&attrs["customer_id"]),
        client_ip,
        user_agent,
        refund_of: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revenue::validate_conversion;
    use serde_json::json;

    fn event(name: &str, test_mode: bool, kind: &str, attrs: Value) -> Value {
        json!({"meta": {"event_name": name, "test_mode": test_mode, "custom_data": {
                   "slimlytics_client_ip": "203.0.113.9", "slimlytics_user_agent": "UA"}},
               "data": {"type": kind, "id": "1001", "attributes": attrs}})
    }

    fn random_secret() -> String {
        uuid::Uuid::new_v4().simple().to_string()
    }

    fn sign(body: &[u8], secret: &str) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn verifies_signatures_and_rejects_tampering_and_garbage() {
        let secret = random_secret();
        let body = br#"{"meta":{"event_name":"order_created"}}"#;
        let sig = sign(body, &secret);
        assert!(verify_signature(body, &sig, &secret));
        assert!(verify_signature(body, &sig.to_uppercase(), &secret));
        assert!(!verify_signature(b"{}", &sig, &secret), "tampered");
        assert!(!verify_signature(body, &sig, &random_secret()), "forged");
        assert!(!verify_signature(body, "", &secret));
        assert!(!verify_signature(body, &sig[..62], &secret));
        assert!(!verify_signature(body, &"zz".repeat(32), &secret));
        assert!(!verify_signature(body, "é".repeat(32).as_str(), &secret));
    }

    #[test]
    fn signing_secrets_are_validated_and_api_keys_refused() {
        assert!(valid_signing_secret(&random_secret()));
        assert!(!valid_signing_secret(&format!("eyJ{}", random_secret())));
        assert!(!valid_signing_secret("short"));
        assert!(!valid_signing_secret(&format!("{} x", random_secret())));
        assert!(!valid_signing_secret(&"a".repeat(41)));
    }

    #[test]
    fn maps_paid_orders_with_hints_and_currency_exponents() {
        let e = event(
            "order_created",
            true,
            "orders",
            json!({"status": "paid", "currency": "usd", "total": 4900, "customer_id": 77}),
        );
        let Mapped::Sale(input) = map_event(&e, false) else {
            panic!("not a sale")
        };
        assert_eq!(input.idempotency_key, "lemonsqueezy:order:1001");
        assert_eq!(input.event_name.as_deref(), Some("purchase"));
        assert_eq!(input.amount, 49.0);
        assert_eq!(input.customer_id.as_deref(), Some("77"));
        assert_eq!(input.client_ip.as_deref(), Some("203.0.113.9"));
        assert_eq!(
            validate_conversion(input, Utc::now()).unwrap().currency,
            "USD"
        );

        let jpy = event(
            "subscription_payment_success",
            false,
            "subscription-invoices",
            json!({"status": "paid", "billing_reason": "renewal", "currency": "JPY", "total": 500}),
        );
        let Mapped::Sale(input) = map_event(&jpy, true) else {
            panic!("not a sale")
        };
        assert_eq!(input.amount, 500.0, "JPY is zero-decimal");
        assert_eq!(input.event_name.as_deref(), Some("subscription_payment"));
        assert_eq!(
            input.idempotency_key,
            "lemonsqueezy:subscription-invoice:1001"
        );
    }

    #[test]
    fn maps_cumulative_refunds_keyed_by_total() {
        let e = event(
            "order_refunded",
            true,
            "orders",
            json!({"status": "partial_refund", "currency": "EUR", "total": 4900,
                   "refunded": true, "refunded_amount": 1000,
                   "refunded_at": "2026-12-22T10:00:00.123456789Z"}),
        );
        let Mapped::Refund(input) = map_event(&e, false) else {
            panic!("not a refund")
        };
        assert_eq!(
            input.idempotency_key,
            "lemonsqueezy:order:1001:refunded:1000"
        );
        assert_eq!(input.refund_of.as_deref(), Some("lemonsqueezy:order:1001"));
        assert_eq!(input.amount, 10.0);
        assert_eq!(
            input.occurred_at.unwrap().timestamp_subsec_nanos(),
            123_456_000
        );
        assert_eq!(
            validate_conversion(
                input,
                time(&e["data"]["attributes"]["refunded_at"]).unwrap()
            )
            .unwrap()
            .kind,
            "refund"
        );
    }

    #[test]
    fn ignores_wrong_mode_unpaid_initial_invoices_and_other_events() {
        let cases = [
            (
                event(
                    "order_created",
                    false,
                    "orders",
                    json!({"test_mode": true, "status": "paid", "currency": "USD", "total": 100}),
                ),
                true,
            ),
            (
                event(
                    "order_created",
                    false,
                    "orders",
                    json!({"status": "paid", "currency": "USD", "total": 100}),
                ),
                false,
            ),
            (
                event(
                    "order_created",
                    true,
                    "orders",
                    json!({"status": "pending", "currency": "USD", "total": 100}),
                ),
                false,
            ),
            (
                event(
                    "order_created",
                    true,
                    "orders",
                    json!({"status": "paid", "currency": "USD", "total": 0}),
                ),
                false,
            ),
            (
                event(
                    "order_refunded",
                    true,
                    "orders",
                    json!({"status": "paid", "currency": "USD", "total": 100, "refunded_amount": 0}),
                ),
                false,
            ),
            (
                event(
                    "subscription_payment_success",
                    true,
                    "subscription-invoices",
                    json!({"status": "paid", "billing_reason": "initial", "currency": "USD", "total": 100}),
                ),
                false,
            ),
            (
                event(
                    "order_created",
                    true,
                    "subscriptions",
                    json!({"status": "paid", "currency": "USD", "total": 100}),
                ),
                false,
            ),
            (
                event("subscription_updated", true, "subscriptions", json!({})),
                false,
            ),
            (
                json!({"meta": {"event_name": "order_created"}, "data": {}}),
                false,
            ),
        ];
        for (e, live) in &cases {
            assert!(matches!(map_event(e, *live), Mapped::Ignored(_)), "{e}");
        }
    }
}
