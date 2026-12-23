//! Opt-in RevenueCat adapter for the shared conversion pipeline (`crate::revenue`).
//!
//! A site owner adds a webhook in their own RevenueCat project with an Authorization header
//! value they choose and pastes the same value here. RevenueCat does not sign webhook bodies;
//! that shared value, compared in constant time, is its authentication mechanism. Slimlytics
//! only *receives* webhooks: it never holds a RevenueCat API key, never calls RevenueCat, and so
//! can never change subscriptions, grant entitlements or charge customers.
//!
//! Each store transaction is one sale (`revenuecat:transaction:{transaction_id}`). RevenueCat
//! reports a refund as a `CANCELLATION` with `cancel_reason=CUSTOMER_SUPPORT` and a negative
//! price for that same transaction, so every refund is full and keyed per transaction.

use crate::revenue::ConversionInput;
use crate::stripe_revenue::Mapped;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

/// Webhook event types that carry revenue. RevenueCat sends every type to a webhook; the
/// others are acknowledged and ignored.
pub const EVENTS: &[&str] = &[
    "INITIAL_PURCHASE",
    "RENEWAL",
    "NON_RENEWING_PURCHASE",
    "CANCELLATION",
];

/// Prefixes of RevenueCat API keys (secret, platform SDK and Stripe/web billing keys), which
/// must never be pasted as the webhook value.
const API_KEY_PREFIXES: &[&str] = &["sk_", "atk_", "appl_", "goog_", "amzn_", "strp_", "rcb_"];

/// The pipeline idempotency key for a store transaction.
pub fn key(transaction_id: &str) -> String {
    format!("revenuecat:transaction:{transaction_id}")
}

/// Validates a pasted Authorization header value: 32-256 printable ASCII characters (an
/// optional `Bearer ` scheme is allowed), never a RevenueCat API key.
pub fn valid_authorization(value: &str) -> bool {
    let token = value.strip_prefix("Bearer ").unwrap_or(value);
    !API_KEY_PREFIXES.iter().any(|p| token.starts_with(p))
        && (32..=256).contains(&token.len())
        && token.bytes().all(|b| b.is_ascii_graphic())
}

/// Checks a delivery's `Authorization` header against the configured value in constant time.
/// RevenueCat sends the configured value verbatim; a `Bearer ` scheme on either side is
/// accepted so owners may configure it either way.
pub fn verify_authorization(header: &str, expected: &str) -> bool {
    use subtle::ConstantTimeEq;
    let strip = |v: &str| {
        let v = v.trim();
        v.strip_prefix("Bearer ").unwrap_or(v).to_owned()
    };
    let (got, want) = (strip(header), strip(expected));
    !want.is_empty() && bool::from(got.as_bytes().ct_eq(want.as_bytes()))
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(v) if !v.is_empty() => Some(v.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn time_ms(value: &Value) -> Option<DateTime<Utc>> {
    value.as_i64().and_then(DateTime::from_timestamp_millis)
}

/// Optional first-party attribution hints the app stored as subscriber attributes
/// (`{"slimlytics_client_ip": {"value": "…"}}`).
fn hints(attributes: &Value) -> (Option<String>, Option<String>) {
    let value = |name: &str| attributes[name]["value"].clone();
    crate::paddle_revenue::hints(&json!({
        "slimlytics_client_ip": value("slimlytics_client_ip"),
        "slimlytics_user_agent": value("slimlytics_user_agent"),
    }))
}

/// Maps a verified webhook. `event.environment` must match the connection (`SANDBOX` for a
/// sandbox connection, `PRODUCTION` for live), so sandbox purchases never count as revenue.
pub fn map_event(body: &Value, live_mode: bool) -> Mapped {
    let event = &body["event"];
    let expected = if live_mode { "PRODUCTION" } else { "SANDBOX" };
    if event["environment"].as_str() != Some(expected) {
        return Mapped::Ignored("webhook environment does not match the connection");
    }
    // Family access can carry the purchaser's price without a separate payment.
    if event["is_family_share"] == true {
        return Mapped::Ignored("family sharing does not represent a payment");
    }
    let kind = event["type"].as_str().unwrap_or("");
    let refund = match kind {
        "INITIAL_PURCHASE" | "RENEWAL" | "NON_RENEWING_PURCHASE" => false,
        "CANCELLATION" if event["cancel_reason"].as_str() == Some("CUSTOMER_SUPPORT") => true,
        "CANCELLATION" => return Mapped::Ignored("cancellation is not a refund"),
        _ => return Mapped::Ignored("webhook event is not used for revenue"),
    };
    let (Some(transaction), Some(currency)) =
        (text(&event["transaction_id"]), text(&event["currency"]))
    else {
        return Mapped::Ignored("webhook has no transaction id or currency");
    };
    // A sale must never occupy the key reserved for another transaction's refund.
    if transaction.ends_with(":refund") {
        return Mapped::Ignored("ambiguous transaction id");
    }
    let event_time = time_ms(&event["event_timestamp_ms"]);
    let occurred_at = if refund {
        event_time
    } else {
        time_ms(&event["purchased_at_ms"]).or(event_time)
    };
    if occurred_at.is_none() {
        return Mapped::Ignored("webhook has no valid timestamp");
    }
    let currency = currency.to_ascii_uppercase();
    // Prices are decimals in the purchased currency; `price` is a USD estimate and unused.
    let Some(price) = event["price_in_purchased_currency"]
        .as_f64()
        .filter(|p| p.is_finite())
    else {
        return Mapped::Ignored("webhook has no price in the purchased currency");
    };
    let sale_key = key(&transaction);
    if refund {
        if price >= 0.0 {
            return Mapped::Ignored("refund has no negative price");
        }
        return Mapped::Refund(ConversionInput {
            idempotency_key: format!("{sale_key}:refund"),
            kind: Some("refund".into()),
            event_name: None,
            amount: -price,
            currency,
            occurred_at,
            customer_id: None,
            client_ip: None,
            user_agent: None,
            refund_of: Some(sale_key),
        });
    }
    // Free trials and introductory zero-price periods are not revenue.
    if price <= 0.0 {
        return Mapped::Ignored("payment charged nothing");
    }
    let (client_ip, user_agent) = hints(&event["subscriber_attributes"]);
    Mapped::Sale(ConversionInput {
        idempotency_key: sale_key,
        kind: None,
        event_name: Some(
            match kind {
                "INITIAL_PURCHASE" => "subscription_start",
                "RENEWAL" => "subscription_payment",
                _ => "purchase",
            }
            .into(),
        ),
        amount: price,
        currency,
        occurred_at,
        customer_id: text(&event["original_app_user_id"]).or_else(|| text(&event["app_user_id"])),
        client_ip,
        user_agent,
        refund_of: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revenue::validate_conversion;

    fn random_value() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    }

    fn event(kind: &str, environment: &str, fields: Value) -> Value {
        let mut e = json!({"type": kind, "environment": environment, "transaction_id": "1000000123",
                           "currency": "usd", "price_in_purchased_currency": 9.99,
                           "purchased_at_ms": 1_766_400_000_000_i64,
                           "event_timestamp_ms": 1_766_400_100_000_i64, "app_user_id": "u1",
                           "subscriber_attributes": {
                               "slimlytics_client_ip": {"value": "203.0.113.9", "updated_at_ms": 1},
                               "slimlytics_user_agent": {"value": "UA", "updated_at_ms": 1}}});
        if let (Some(t), Value::Object(f)) = (e.as_object_mut(), fields) {
            t.extend(f);
        }
        json!({"api_version": "1.0", "event": e})
    }

    #[test]
    fn verifies_authorization_in_either_form_and_rejects_others() {
        let value = random_value();
        assert!(verify_authorization(&value, &value));
        assert!(verify_authorization(&format!("Bearer {value}"), &value));
        assert!(verify_authorization(&value, &format!("Bearer {value}")));
        assert!(!verify_authorization(&random_value(), &value), "wrong");
        assert!(!verify_authorization("", &value), "missing");
        assert!(!verify_authorization(&value[..40], &value), "prefix");
        assert!(!verify_authorization("", ""));
    }

    #[test]
    fn authorization_values_are_validated_and_api_keys_refused() {
        assert!(valid_authorization(&random_value()));
        assert!(valid_authorization(&format!("Bearer {}", random_value())));
        for prefix in API_KEY_PREFIXES {
            assert!(!valid_authorization(&format!("{prefix}{}", random_value())));
        }
        assert!(!valid_authorization("short"));
        assert!(!valid_authorization(&format!("{} x", random_value())));
        assert!(!valid_authorization(&"a".repeat(257)));
    }

    #[test]
    fn family_access_never_creates_sales_or_refunds() {
        for kind in EVENTS {
            let price = if *kind == "CANCELLATION" { -9.99 } else { 9.99 };
            let mut body = event(
                kind,
                "SANDBOX",
                json!({
                    "is_family_share": true, "cancel_reason": "CUSTOMER_SUPPORT",
                    "price_in_purchased_currency": price
                }),
            );
            assert!(
                matches!(map_event(&body, false), Mapped::Ignored(_)),
                "{kind}"
            );
            body["event"]["is_family_share"] = json!(false);
            assert!(
                !matches!(map_event(&body, false), Mapped::Ignored(_)),
                "{kind}"
            );
        }
    }

    #[test]
    fn maps_purchases_with_hints_and_currencies() {
        let Mapped::Sale(input) =
            map_event(&event("INITIAL_PURCHASE", "SANDBOX", json!({})), false)
        else {
            panic!("not a sale")
        };
        assert_eq!(input.idempotency_key, "revenuecat:transaction:1000000123");
        assert_eq!(input.event_name.as_deref(), Some("subscription_start"));
        assert_eq!(input.amount, 9.99);
        assert_eq!(input.customer_id.as_deref(), Some("u1"));
        assert_eq!(input.client_ip.as_deref(), Some("203.0.113.9"));
        assert_eq!(input.user_agent.as_deref(), Some("UA"));
        assert_eq!(
            input.occurred_at.unwrap().timestamp_millis(),
            1_766_400_000_000
        );
        let now = input.occurred_at.unwrap();
        assert_eq!(validate_conversion(input, now).unwrap().currency, "USD");

        let jpy = event(
            "RENEWAL",
            "PRODUCTION",
            json!({"currency": "JPY", "price_in_purchased_currency": 500,
                   "subscriber_attributes": {}}),
        );
        let Mapped::Sale(input) = map_event(&jpy, true) else {
            panic!("not a sale")
        };
        assert_eq!(input.amount, 500.0);
        assert_eq!(input.event_name.as_deref(), Some("subscription_payment"));
        assert_eq!(input.client_ip, None, "missing attribution stays unknown");

        let one_off = event("NON_RENEWING_PURCHASE", "SANDBOX", json!({}));
        let Mapped::Sale(input) = map_event(&one_off, false) else {
            panic!("not a sale")
        };
        assert_eq!(input.event_name.as_deref(), Some("purchase"));
    }

    #[test]
    fn maps_customer_support_cancellations_as_full_refunds() {
        let e = event(
            "CANCELLATION",
            "SANDBOX",
            json!({"cancel_reason": "CUSTOMER_SUPPORT", "price_in_purchased_currency": -9.99}),
        );
        let Mapped::Refund(input) = map_event(&e, false) else {
            panic!("not a refund")
        };
        assert_eq!(
            input.idempotency_key,
            "revenuecat:transaction:1000000123:refund"
        );
        assert_eq!(
            input.refund_of.as_deref(),
            Some("revenuecat:transaction:1000000123")
        );
        assert_eq!(input.amount, 9.99);
        assert_eq!(
            input.occurred_at.unwrap().timestamp_millis(),
            1_766_400_100_000
        );
        let now = input.occurred_at.unwrap();
        assert_eq!(validate_conversion(input, now).unwrap().kind, "refund");
    }

    #[test]
    fn ignores_wrong_environment_trials_cancellations_and_other_events() {
        let cases = [
            (
                event("RENEWAL", "SANDBOX", json!({"transaction_id":"123:refund"})),
                false,
            ),
            (
                event(
                    "RENEWAL",
                    "SANDBOX",
                    json!({"purchased_at_ms":null,"event_timestamp_ms":null}),
                ),
                false,
            ),
            (event("RENEWAL", "PRODUCTION", json!({})), false),
            (event("RENEWAL", "SANDBOX", json!({})), true),
            (
                event("RENEWAL", "SANDBOX", json!({"environment": null})),
                false,
            ),
            (
                event(
                    "INITIAL_PURCHASE",
                    "SANDBOX",
                    json!({"price_in_purchased_currency": 0, "period_type": "TRIAL"}),
                ),
                false,
            ),
            (
                event(
                    "CANCELLATION",
                    "SANDBOX",
                    json!({"cancel_reason": "UNSUBSCRIBE"}),
                ),
                false,
            ),
            (
                event(
                    "CANCELLATION",
                    "SANDBOX",
                    json!({"cancel_reason": "CUSTOMER_SUPPORT"}),
                ),
                false,
            ),
            (
                event("RENEWAL", "SANDBOX", json!({"currency": null})),
                false,
            ),
            (
                event(
                    "RENEWAL",
                    "SANDBOX",
                    json!({"price_in_purchased_currency": null}),
                ),
                false,
            ),
            (event("PRODUCT_CHANGE", "SANDBOX", json!({})), false),
            (event("TEST", "SANDBOX", json!({})), false),
            (json!({"event": {}}), false),
            (json!(null), false),
        ];
        for (e, live) in &cases {
            assert!(matches!(map_event(e, *live), Mapped::Ignored(_)), "{e}");
        }
    }
}
