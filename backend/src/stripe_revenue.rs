//! Opt-in Stripe adapter for the shared conversion pipeline (`crate::revenue`).
//!
//! A site owner pastes the signing secret of a webhook endpoint they created in their own
//! Stripe account. Slimlytics only *receives* signed events: it never holds a Stripe API key,
//! never calls Stripe, and so can never change subscriptions or charge customers.
//!
//! Each verified event is mapped to a [`ConversionInput`] and recorded through the same
//! validation, idempotency, refund and attribution rules as `POST /api/conversions`.

use crate::revenue::ConversionInput;
use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

/// Signature timestamps older or newer than this are replays.
pub const SIGNATURE_TOLERANCE_SECONDS: i64 = 300;

/// What a verified Stripe event means for the conversion pipeline.
#[derive(Debug)]
pub enum Mapped {
    /// A paid sale, keyed by its payment so refunds can find it.
    Sale(ConversionInput),
    /// A succeeded refund. `refund_of` points at the sale's key.
    Refund(ConversionInput),
    /// Acknowledged but not recorded (unsupported type, unpaid, other mode, ...).
    Ignored(&'static str),
}

/// Zero-decimal currencies per Stripe; amounts are already whole units.
const ZERO_DECIMAL: &[&str] = &[
    "BIF", "CLP", "DJF", "GNF", "JPY", "KMF", "KRW", "MGA", "PYG", "RWF", "VND", "VUV", "XAF",
    "XOF", "XPF",
];
/// Three-decimal currencies per Stripe.
const THREE_DECIMAL: &[&str] = &["BHD", "JOD", "KWD", "OMR", "TND"];

/// Converts a Stripe minor-unit amount into major units for `currency`.
pub fn major_units(minor: i64, currency: &str) -> f64 {
    let upper = currency.to_ascii_uppercase();
    let divisor = if ZERO_DECIMAL.contains(&upper.as_str()) {
        1.0
    } else if THREE_DECIMAL.contains(&upper.as_str()) {
        1000.0
    } else {
        100.0
    };
    minor as f64 / divisor
}

/// The pipeline idempotency key for a Stripe object ID.
pub fn key(id: &str) -> String {
    format!("stripe:{id}")
}

/// Validates the format of a pasted webhook signing secret.
pub fn valid_signing_secret(secret: &str) -> bool {
    secret.starts_with("whsec_")
        && (16..=256).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn timestamp(value: &Value) -> Option<DateTime<Utc>> {
    value
        .as_i64()
        .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single())
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|v| !v.is_empty()).map(str::to_owned)
}

/// Stripe fields may hold an ID or an expanded object.
fn id_of(value: &Value) -> Option<String> {
    text(value).or_else(|| text(&value["id"]))
}

/// Optional first-party attribution hints the merchant copied into metadata.
fn hints(metadata: &[&Value]) -> (Option<String>, Option<String>) {
    for m in metadata {
        let ip = text(&m["slimlytics_client_ip"]);
        let ua = text(&m["slimlytics_user_agent"]);
        if let (Some(ip), Some(ua)) = (ip, ua) {
            if ip.parse::<std::net::IpAddr>().is_ok() && ua.len() <= 1024 {
                return (Some(ip), Some(ua));
            }
        }
    }
    (None, None)
}

fn sale(
    payment: String,
    event_name: &str,
    minor: i64,
    currency: &str,
    at: Option<DateTime<Utc>>,
    customer: Option<String>,
    metadata: &[&Value],
) -> Mapped {
    let (client_ip, user_agent) = hints(metadata);
    Mapped::Sale(ConversionInput {
        idempotency_key: key(&payment),
        kind: None,
        event_name: Some(event_name.into()),
        amount: major_units(minor, currency),
        currency: currency.into(),
        occurred_at: at,
        customer_id: customer,
        client_ip,
        user_agent,
        refund_of: None,
    })
}

/// Maps a verified Stripe event. `live_mode` is the connection's mode; events from the other
/// mode are ignored so sandbox traffic never mixes with live revenue.
pub fn map_event(event: &Value, live_mode: bool) -> Mapped {
    if event["livemode"].as_bool() != Some(live_mode) {
        return Mapped::Ignored("event mode does not match the connection");
    }
    let object = &event["data"]["object"];
    let created = timestamp(&event["created"]);
    match event["type"].as_str().unwrap_or("") {
        "checkout.session.completed" | "checkout.session.async_payment_succeeded" => {
            // Subscription checkouts are counted from their paid invoices instead.
            if object["mode"].as_str() != Some("payment") {
                return Mapped::Ignored("subscription checkouts are counted from invoice.paid");
            }
            if object["payment_status"].as_str() != Some("paid") {
                return Mapped::Ignored("checkout session is not paid yet");
            }
            let (Some(payment), Some(minor), Some(currency)) = (
                id_of(&object["payment_intent"]),
                object["amount_total"].as_i64(),
                text(&object["currency"]),
            ) else {
                return Mapped::Ignored("checkout session has no payment amount");
            };
            sale(
                payment,
                "purchase",
                minor,
                &currency,
                created,
                id_of(&object["customer"]),
                &[&object["metadata"]],
            )
        }
        "invoice.paid" => {
            let (Some(minor), Some(currency)) =
                (object["amount_paid"].as_i64(), text(&object["currency"]))
            else {
                return Mapped::Ignored("invoice has no paid amount");
            };
            if minor <= 0 {
                return Mapped::Ignored("invoice paid nothing");
            }
            // Older API versions expose the payment intent; refunds reference it.
            let intent = object["payments"]["data"]
                .as_array()
                .and_then(|payments| match payments.as_slice() {
                    [one] if one["status"] == "paid" && object["payments"]["has_more"] != true => {
                        id_of(&one["payment"]["payment_intent"])
                    }
                    _ => None,
                });
            let Some(payment) = id_of(&object["payment_intent"])
                .or(intent)
                .or_else(|| id_of(&object["id"]))
            else {
                return Mapped::Ignored("invoice has no ID");
            };
            let at = timestamp(&object["status_transitions"]["paid_at"]).or(created);
            sale(
                payment,
                "subscription_payment",
                minor,
                &currency,
                at,
                id_of(&object["customer"]),
                &[
                    &object["metadata"],
                    &object["subscription_details"]["metadata"],
                    &object["parent"]["subscription_details"]["metadata"],
                ],
            )
        }
        "refund.created" | "refund.updated" | "charge.refund.updated" => {
            if object["status"].as_str() != Some("succeeded") {
                return Mapped::Ignored("refund has not succeeded");
            }
            let (Some(id), Some(payment), Some(minor), Some(currency)) = (
                id_of(&object["id"]),
                id_of(&object["payment_intent"]),
                object["amount"].as_i64(),
                text(&object["currency"]),
            ) else {
                return Mapped::Ignored("refund has no payment intent or amount");
            };
            Mapped::Refund(ConversionInput {
                idempotency_key: key(&id),
                kind: Some("refund".into()),
                event_name: None,
                amount: major_units(minor, &currency),
                currency,
                occurred_at: timestamp(&object["created"]).or(created),
                customer_id: None,
                client_ip: None,
                user_agent: None,
                refund_of: Some(key(&payment)),
            })
        }
        _ => Mapped::Ignored("event type is not used for revenue"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revenue::validate_conversion;
    use serde_json::json;

    fn event(kind: &str, object: Value) -> Value {
        json!({"id": "evt_fixture", "type": kind, "livemode": false,
               "created": Utc::now().timestamp(), "data": {"object": object}})
    }

    #[test]
    fn maps_paid_one_time_checkout_to_a_sale_with_hints() {
        let e = event(
            "checkout.session.completed",
            json!({"mode": "payment", "payment_status": "paid", "payment_intent": "pi_fixture1",
                   "amount_total": 4900, "currency": "usd", "customer": "cus_fixture",
                   "metadata": {"slimlytics_client_ip": "203.0.113.5", "slimlytics_user_agent": "UA"}}),
        );
        let Mapped::Sale(input) = map_event(&e, false) else {
            panic!("not a sale")
        };
        assert_eq!(input.idempotency_key, "stripe:pi_fixture1");
        assert_eq!(input.amount, 49.0);
        assert_eq!(input.client_ip.as_deref(), Some("203.0.113.5"));
        let v = validate_conversion(input, Utc::now()).unwrap();
        assert_eq!(v.currency, "USD");
        assert_eq!(v.kind, "conversion");
    }

    #[test]
    fn missing_or_partial_hints_leave_attribution_empty() {
        let e = event(
            "checkout.session.completed",
            json!({"mode": "payment", "payment_status": "paid", "payment_intent": "pi_fixture2",
                   "amount_total": 500, "currency": "jpy", "metadata": {"slimlytics_client_ip": "203.0.113.5"}}),
        );
        let Mapped::Sale(input) = map_event(&e, false) else {
            panic!("not a sale")
        };
        assert!(input.client_ip.is_none() && input.user_agent.is_none());
        assert_eq!(input.amount, 500.0, "JPY is zero-decimal");
        assert!(validate_conversion(input, Utc::now()).is_ok());
    }

    #[test]
    fn maps_paid_invoices_and_succeeded_refunds() {
        let e = event(
            "invoice.paid",
            json!({"id": "in_fixture", "amount_paid": 1999, "currency": "eur",
                   "parent": {"subscription_details": {"metadata": {}}}}),
        );
        let Mapped::Sale(input) = map_event(&e, false) else {
            panic!("not a sale")
        };
        assert_eq!(input.idempotency_key, "stripe:in_fixture");
        assert_eq!(input.event_name.as_deref(), Some("subscription_payment"));
        assert_eq!(input.amount, 19.99);

        let e = event(
            "refund.created",
            json!({"id": "re_fixture", "status": "succeeded", "payment_intent": "pi_fixture1",
                   "amount": 1000, "currency": "usd", "created": Utc::now().timestamp()}),
        );
        let Mapped::Refund(input) = map_event(&e, false) else {
            panic!("not a refund")
        };
        assert_eq!(input.refund_of.as_deref(), Some("stripe:pi_fixture1"));
        assert_eq!(input.amount, 10.0);
        assert_eq!(
            validate_conversion(input, Utc::now()).unwrap().kind,
            "refund"
        );
    }

    #[test]
    fn ignores_unpaid_subscription_pending_and_cross_mode_events() {
        let unpaid = event(
            "checkout.session.completed",
            json!({"mode": "payment", "payment_status": "unpaid", "payment_intent": "pi_x1234567"}),
        );
        let subscription = event(
            "checkout.session.completed",
            json!({"mode": "subscription", "payment_status": "paid"}),
        );
        let pending = event(
            "refund.created",
            json!({"id": "re_x", "status": "pending", "payment_intent": "pi_x", "amount": 1, "currency": "usd"}),
        );
        let other = event("customer.subscription.updated", json!({}));
        for e in [&unpaid, &subscription, &pending, &other] {
            assert!(matches!(map_event(e, false), Mapped::Ignored(_)), "{e}");
        }
        let mut live = event(
            "invoice.paid",
            json!({"id": "in_live", "amount_paid": 100, "currency": "usd"}),
        );
        assert!(matches!(map_event(&live, true), Mapped::Ignored(_)));
        live["livemode"] = json!(true);
        assert!(matches!(map_event(&live, true), Mapped::Sale(_)));
    }

    #[test]
    fn currency_exponents_and_secret_format() {
        assert_eq!(major_units(50000, "ugx"), 500.0);
        let invoice = event(
            "invoice.paid",
            json!({"id":"in_test", "amount_paid":500, "currency":"usd", "payments":{"data":[{"status":"paid","payment":{"payment_intent":"pi_modern"}}]}}),
        );
        let Mapped::Sale(sale) = map_event(&invoice, false) else {
            panic!()
        };
        assert_eq!(sale.idempotency_key, "stripe:pi_modern");
        assert_eq!(major_units(1234, "usd"), 12.34);
        assert_eq!(major_units(1234, "KRW"), 1234.0);
        assert_eq!(major_units(1234, "kwd"), 1.234);
        let random = uuid::Uuid::new_v4().simple().to_string();
        assert!(valid_signing_secret(&format!("whsec_{random}")));
        assert!(
            !valid_signing_secret(&format!("sk_{random}")),
            "API keys are refused"
        );
        assert!(!valid_signing_secret("whsec_short"));
        assert!(!valid_signing_secret("whsec_has space in it"));
    }
}
