use serde_json::json;
use slimlytics_backend::alerts::NOT_FOUND_EVENTS;
use slimlytics_backend::privacy::{
    sanitize_auto_event_properties, sanitize_url, AUTO_NOT_FOUND_EVENT,
};

#[test]
fn strips_query_and_fragment_but_keeps_path() {
    assert_eq!(
        sanitize_url("https://example.com/docs/page?email=a%40b.com&utm_source=x#private").unwrap(),
        "https://example.com/docs/page"
    );
}

#[test]
fn rejects_non_http_urls() {
    assert_eq!(
        sanitize_url("https://user:pass@site.test/").unwrap(),
        "https://site.test/"
    );
    assert!(sanitize_url("javascript:alert(1)").is_err());
}

/// Random per run: no fixed fixture value can leak into, or be matched by, the sanitizer.
fn random_secret() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[test]
fn tracker_404_events_feed_the_404_spike_alert() {
    assert_eq!(AUTO_NOT_FOUND_EVENT, "404");
    assert!(NOT_FOUND_EVENTS.contains(&AUTO_NOT_FOUND_EVENT));
}

#[test]
fn automatic_events_keep_only_allowlisted_properties() {
    let secret = random_secret();
    let cleaned = sanitize_auto_event_properties(
        "outbound",
        json!({"url": format!("https://other.test/a?token={secret}#x"), "label": secret, "value": secret}),
    );
    assert_eq!(cleaned, json!({"url": "https://other.test/a"}));
    assert!(!cleaned.to_string().contains(&secret));

    let form = sanitize_auto_event_properties(
        "form_submit",
        json!({"form": "contact", "method": "post", "action": format!("https://site.test/send?email={secret}"),
               "email": secret, "fields": {"name": secret}}),
    );
    assert_eq!(
        form,
        json!({"form": "contact", "method": "post", "action": "https://site.test/send"})
    );
}

#[test]
fn automatic_events_drop_invalid_urls_and_cap_strings_and_numbers() {
    let cleaned = sanitize_auto_event_properties(
        "js_error",
        json!({"message": "word ".repeat(2_000), "source": "javascript:alert(1)", "line": 12, "column": -4, "kind": "error"}),
    );
    assert_eq!(cleaned["message"], "Error");
    assert!(cleaned.get("source").is_none());
    assert_eq!(cleaned["line"], 12);
    assert!(cleaned.get("column").is_none());

    let scroll = sanitize_auto_event_properties("scroll_depth", json!({"depth": 250, "y": 9}));
    assert_eq!(scroll, json!({}));
    let scroll = sanitize_auto_event_properties("scroll_depth", json!({"depth": 75}));
    assert_eq!(scroll, json!({"depth": 75}));
}

#[test]
fn error_messages_are_re_sanitized_on_the_server() {
    let secret = random_secret();
    let cleaned = sanitize_auto_event_properties(
        "js_error",
        json!({"message": format!("failed https://api.test/x?k={secret} for user@example.test"), "kind": "error"}),
    );
    let message = cleaned["message"].as_str().unwrap();
    assert!(!message.contains(&secret));
    assert!(!message.contains("user@example.test"));
    assert_eq!(message, "Error");
}

#[test]
fn custom_events_are_left_unchanged() {
    let original = json!({"plan": "pro", "nested": {"a": 1}});
    assert_eq!(
        sanitize_auto_event_properties("signup", original.clone()),
        original
    );
}

#[test]
fn malformed_automatic_payloads_become_empty_objects() {
    assert_eq!(
        sanitize_auto_event_properties("404", json!("not-an-object")),
        json!({})
    );
    assert_eq!(
        sanitize_auto_event_properties("404", json!({"path": "/missing?email=a@b.test"})),
        json!({"path": "/missing"})
    );
}
