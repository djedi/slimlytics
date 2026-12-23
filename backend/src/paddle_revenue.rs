//! Opt-in Paddle Billing adapter for the shared conversion pipeline (`crate::revenue`).
//!
//! A site owner pastes the secret key of a notification destination they created in their own
//! Paddle account. Slimlytics only *receives* signed notifications: it never holds a Paddle API
//! key, never calls Paddle, and so can never change subscriptions or charge customers.
//!
//! Each verified notification is mapped to a [`ConversionInput`] and recorded through the same
//! validation, idempotency, refund and attribution rules as `POST /api/conversions`.

use crate::revenue::ConversionInput;
use crate::stripe_revenue::{major_units, Mapped};
use chrono::{DateTime, Utc};
use serde_json::Value;

/// Signature timestamps older or newer than this are replays.
pub const SIGNATURE_TOLERANCE_SECONDS: i64 = 300;

/// Notification types to subscribe the destination to.
pub const EVENTS: &[&str] = &[
    "transaction.completed",
    "adjustment.created",
    "adjustment.updated",
];

/// The pipeline idempotency key for a Paddle entity ID.
pub fn key(id: &str) -> String {
    format!("paddle:{id}")
}

/// Validates a pasted notification secret key. Paddle API keys are refused outright.
pub fn valid_secret_key(secret: &str) -> bool {
    !secret.contains("apikey")
        && (32..=256).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Verifies a `Paddle-Signature` header (`ts=…;h1=…[;h1=…]`): HMAC-SHA256 of `"{ts}:{body}"`
/// keyed with the destination's secret, with `ts` within `tolerance_seconds` of `now`.
pub fn verify_signature(
    body: &[u8],
    header: &str,
    secret: &str,
    now: i64,
    tolerance_seconds: i64,
) -> bool {
    use hmac::{Hmac, KeyInit, Mac};
    let mut ts = None;
    let mut signatures = Vec::new();
    for part in header.split(';') {
        match part.trim().split_once('=') {
            Some(("ts", v)) => ts = v.parse::<i64>().ok(),
            Some(("h1", v)) => signatures.push(v),
            _ => {}
        }
    }
    let Some(ts) = ts else { return false };
    if tolerance_seconds < 0 || now.abs_diff(ts) > tolerance_seconds as u64 || signatures.is_empty()
    {
        return false;
    }
    signatures.into_iter().any(|hex| {
        let Some(expected) = decode_hex(hex) else {
            return false;
        };
        let mut mac =
            Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key");
        mac.update(ts.to_string().as_bytes());
        mac.update(b":");
        mac.update(body);
        mac.verify_slice(&expected).is_ok()
    })
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if hex.len() != 64 {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|v| !v.is_empty()).map(str::to_owned)
}

fn time(value: &Value) -> Option<DateTime<Utc>> {
    value
        .as_str()
        .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
        .map(|t| t.with_timezone(&Utc))
}

/// Paddle amounts are strings in the currency's lowest denomination.
fn minor(value: &Value) -> Option<i64> {
    value
        .as_str()
        .and_then(|v| v.parse().ok())
        .or_else(|| value.as_i64())
}

/// Optional first-party attribution hints the merchant passed as `custom_data`.
pub(crate) fn hints(custom: &Value) -> (Option<String>, Option<String>) {
    let ip = text(&custom["slimlytics_client_ip"]);
    let ua = text(&custom["slimlytics_user_agent"]);
    match (ip, ua) {
        (Some(ip), Some(ua)) if ip.parse::<std::net::IpAddr>().is_ok() && ua.len() <= 1024 => {
            (Some(ip), Some(ua))
        }
        _ => (None, None),
    }
}

/// Maps a verified Paddle Billing notification. Paddle sandbox and live are separate
/// accounts with separate secrets, so the mode comes from the connection, not the payload.
pub fn map_event(event: &Value) -> Mapped {
    let data = &event["data"];
    let occurred = time(&event["occurred_at"]);
    match event["event_type"].as_str().unwrap_or("") {
        "transaction.completed" => {
            if data["status"].as_str() != Some("completed") {
                return Mapped::Ignored("transaction is not completed");
            }
            let totals = &data["details"]["totals"];
            let (Some(id), Some(amount), Some(currency)) = (
                text(&data["id"]),
                minor(&totals["grand_total"]).or_else(|| minor(&totals["total"])),
                text(&data["currency_code"]),
            ) else {
                return Mapped::Ignored("transaction has no total");
            };
            if amount <= 0 {
                return Mapped::Ignored("transaction charged nothing");
            }
            let recurring = !data["subscription_id"].is_null()
                || data["origin"].as_str() == Some("subscription_recurring");
            let (client_ip, user_agent) = hints(&data["custom_data"]);
            Mapped::Sale(ConversionInput {
                idempotency_key: key(&id),
                kind: None,
                event_name: Some(
                    if recurring {
                        "subscription_payment"
                    } else {
                        "purchase"
                    }
                    .into(),
                ),
                amount: major_units(amount, &currency),
                currency,
                occurred_at: occurred.or_else(|| time(&data["billed_at"])),
                customer_id: text(&data["customer_id"]),
                client_ip,
                user_agent,
                refund_of: None,
            })
        }
        "adjustment.created" | "adjustment.updated" => {
            if !matches!(data["action"].as_str(), Some("refund" | "chargeback")) {
                return Mapped::Ignored("adjustment is not a refund or chargeback");
            }
            if data["status"].as_str() != Some("approved") {
                return Mapped::Ignored("adjustment is not approved");
            }
            let (Some(id), Some(transaction), Some(amount), Some(currency)) = (
                text(&data["id"]),
                text(&data["transaction_id"]),
                minor(&data["totals"]["total"]),
                text(&data["currency_code"]),
            ) else {
                return Mapped::Ignored("adjustment has no transaction or total");
            };
            Mapped::Refund(ConversionInput {
                idempotency_key: key(&id),
                kind: Some("refund".into()),
                event_name: None,
                amount: major_units(amount, &currency),
                currency,
                // Creation can precede approval by weeks. Match PostgreSQL precision
                // whether recorded immediately or held until the sale arrives.
                occurred_at: time(&data["updated_at"])
                    .or(occurred)
                    .or_else(|| time(&data["created_at"]))
                    .and_then(|at| DateTime::from_timestamp_micros(at.timestamp_micros())),
                customer_id: None,
                client_ip: None,
                user_agent: None,
                refund_of: Some(key(&transaction)),
            })
        }
        _ => Mapped::Ignored("notification type is not used for revenue"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revenue::validate_conversion;
    use serde_json::json;

    fn event(kind: &str, data: Value) -> Value {
        json!({"event_id": "evt_fixture", "event_type": kind,
               "occurred_at": Utc::now().to_rfc3339(), "data": data})
    }

    fn random_secret() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    }

    fn sign(body: &[u8], secret: &str, ts: i64) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}:").as_bytes());
        mac.update(body);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("ts={ts};h1={hex}")
    }

    #[test]
    fn verifies_signatures_and_rejects_tampering_replays_and_garbage() {
        let secret = random_secret();
        let body = br#"{"event_type":"transaction.completed"}"#;
        let header = sign(body, &secret, 1_000);
        assert!(verify_signature(body, &header, &secret, 1_100, 300));
        assert!(
            !verify_signature(body, &header, &secret, 1_400, 300),
            "stale"
        );
        assert!(
            !verify_signature(b"{}", &header, &secret, 1_100, 300),
            "tampered"
        );
        assert!(!verify_signature(
            body,
            &header,
            &random_secret(),
            1_100,
            300
        ));
        assert!(!verify_signature(body, "", &secret, 1_100, 300));
        assert!(!verify_signature(body, "ts=1000", &secret, 1_100, 300));
        assert!(!verify_signature(
            body,
            "ts=-9223372036854775808;h1=00",
            &secret,
            1_100,
            300
        ));
        // During secret rotation Paddle may send several h1 values.
        let rotated = format!("{header};h1={}", "0".repeat(64));
        assert!(verify_signature(body, &rotated, &secret, 1_100, 300));
        let rotated = format!("ts=1000;h1={};{}", "f".repeat(64), &header[8..]);
        assert!(verify_signature(body, &rotated, &secret, 1_100, 300));
    }

    #[test]
    fn secret_keys_are_validated_and_api_keys_refused() {
        assert!(valid_secret_key(&random_secret()));
        assert!(!valid_secret_key(&format!(
            "pdl_sdbx_apikey_{}",
            random_secret()
        )));
        assert!(!valid_secret_key("short"));
        assert!(!valid_secret_key(&format!("{} {}", random_secret(), "x")));
    }

    #[test]
    fn maps_completed_transactions_with_hints_and_currency_exponents() {
        let e = event(
            "transaction.completed",
            json!({"id": "txn_fixture1", "status": "completed", "currency_code": "USD",
                   "origin": "web", "subscription_id": null, "customer_id": "ctm_fixture",
                   "billed_at": Utc::now().to_rfc3339(),
                   "details": {"totals": {"total": "4900", "grand_total": "4900"}},
                   "custom_data": {"slimlytics_client_ip": "203.0.113.5", "slimlytics_user_agent": "UA"}}),
        );
        let Mapped::Sale(input) = map_event(&e) else {
            panic!("not a sale")
        };
        assert_eq!(input.idempotency_key, "paddle:txn_fixture1");
        assert_eq!(input.event_name.as_deref(), Some("purchase"));
        assert_eq!(input.amount, 49.0);
        assert_eq!(input.client_ip.as_deref(), Some("203.0.113.5"));
        assert_eq!(
            validate_conversion(input, Utc::now()).unwrap().currency,
            "USD"
        );

        let jpy = event(
            "transaction.completed",
            json!({"id": "txn_fixture2", "status": "completed", "currency_code": "JPY",
                   "subscription_id": "sub_fixture", "details": {"totals": {"total": "500"}},
                   "custom_data": {"slimlytics_client_ip": "203.0.113.5"}}),
        );
        let Mapped::Sale(input) = map_event(&jpy) else {
            panic!("not a sale")
        };
        assert_eq!(input.amount, 500.0, "JPY is zero-decimal");
        assert_eq!(input.event_name.as_deref(), Some("subscription_payment"));
        assert!(input.client_ip.is_none(), "partial hints are dropped");
    }

    #[test]
    fn completion_of_an_older_invoice_is_a_current_sale() {
        let e = event(
            "transaction.completed",
            json!({
                "id":"txn_invoice", "status":"completed", "currency_code":"USD",
                "billed_at": (Utc::now() - chrono::Duration::days(30)).to_rfc3339(),
                "details":{"totals":{"grand_total":"1250"}}
            }),
        );
        let Mapped::Sale(input) = map_event(&e) else {
            panic!()
        };
        assert!(validate_conversion(input, Utc::now()).is_ok());
    }

    #[test]
    fn refund_uses_approval_not_request_date() {
        let mut e = event(
            "adjustment.updated",
            json!({
                "id":"adj_fixture", "action":"refund", "status":"approved",
                "transaction_id":"txn_fixture", "currency_code":"USD", "totals":{"total":"100"},
                "created_at":"2026-12-01T00:00:00Z", "updated_at":"2026-12-22T00:00:00Z"
            }),
        );
        e["occurred_at"] = json!("2026-12-22T00:00:01Z");
        let Mapped::Refund(input) = map_event(&e) else {
            panic!()
        };
        assert_eq!(input.occurred_at, time(&e["data"]["updated_at"]));
    }

    #[test]
    fn maps_approved_refunds_and_chargebacks() {
        for action in ["refund", "chargeback"] {
            let e = event(
                "adjustment.updated",
                json!({"id": "adj_fixture", "action": action, "status": "approved",
                       "transaction_id": "txn_fixture1", "currency_code": "EUR",
                       "created_at": Utc::now().to_rfc3339(), "totals": {"total": "1000"}}),
            );
            let Mapped::Refund(input) = map_event(&e) else {
                panic!("not a refund")
            };
            assert_eq!(input.idempotency_key, "paddle:adj_fixture");
            assert_eq!(input.refund_of.as_deref(), Some("paddle:txn_fixture1"));
            assert_eq!(input.amount, 10.0);
            assert_eq!(
                validate_conversion(input, Utc::now()).unwrap().kind,
                "refund"
            );
        }
    }

    #[test]
    fn ignores_pending_credits_unpaid_and_other_notifications() {
        let cases = [
            event(
                "adjustment.created",
                json!({"id": "adj_x", "action": "refund", "status": "pending_approval",
                       "transaction_id": "txn_x", "currency_code": "USD", "totals": {"total": "1"}}),
            ),
            event(
                "adjustment.created",
                json!({"id": "adj_y", "action": "credit", "status": "approved",
                       "transaction_id": "txn_x", "currency_code": "USD", "totals": {"total": "1"}}),
            ),
            event(
                "transaction.completed",
                json!({"id": "txn_free", "status": "completed", "currency_code": "USD",
                       "details": {"totals": {"total": "0"}}}),
            ),
            event("transaction.paid", json!({"id": "txn_x", "status": "paid"})),
            event("subscription.updated", json!({})),
        ];
        for e in &cases {
            assert!(matches!(map_event(e), Mapped::Ignored(_)), "{e}");
        }
    }
}
