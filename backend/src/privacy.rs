use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum PrivacyError {
    #[error("invalid URL")]
    InvalidUrl(#[from] url::ParseError),
    #[error("only http(s) URLs are accepted")]
    InvalidScheme,
}

/// Removes all query parameters and fragments before persistence.
pub fn sanitize_url(input: &str) -> Result<String, PrivacyError> {
    let mut url = Url::parse(input)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(PrivacyError::InvalidScheme);
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.into())
}

/// Longest string an automatic event property may carry (matches the tracker's limit).
pub const AUTO_EVENT_PROPERTY_MAX_CHARS: usize = 200;
/// Event name the browser tracker uses for "page not found" views; counted by 404 spike alerts.
pub const AUTO_NOT_FOUND_EVENT: &str = "404";

#[derive(Clone, Copy)]
enum Field {
    /// http(s) URL, reduced to origin and path.
    Url,
    /// Site-relative path without query or fragment.
    Path,
    /// Plain text capped at the given number of characters.
    Text(usize),
    /// Only a known error class, never arbitrary message text.
    Message,
    Int(i64, i64),
    /// Finite number within the inclusive range, rounded to four decimals.
    Number(f64, f64),
    Enum(&'static [&'static str]),
}

/// Property allowlists for the tracker's automatic events. Their names are reserved: any
/// property not listed (form values, DOM text, query strings) is dropped before storage, even
/// if a modified or outdated tracker sends it.
fn auto_event_fields(name: &str) -> Option<&'static [(&'static str, Field)]> {
    const POSITION: Field = Field::Int(1, 10_000_000);
    Some(match name {
        "outbound" => &[("url", Field::Url)],
        "download" => &[("url", Field::Url), ("extension", Field::Text(16))],
        "form_submit" => &[
            ("form", Field::Text(80)),
            ("method", Field::Enum(&["get", "post", "dialog"])),
            ("action", Field::Url),
        ],
        "scroll_depth" => &[("depth", Field::Int(1, 100))],
        "cta_click" => &[("cta", Field::Text(80)), ("element", Field::Text(32))],
        "js_error" => &[
            ("kind", Field::Enum(&["error", "unhandledrejection"])),
            ("message", Field::Message),
            ("source", Field::Url),
            ("line", POSITION),
            ("column", POSITION),
        ],
        AUTO_NOT_FOUND_EVENT => &[("path", Field::Path)],
        "video" => &[
            ("action", Field::Enum(&["play", "progress", "complete"])),
            ("progress", Field::Int(1, 100)),
            ("src", Field::Url),
            ("duration", Field::Int(0, 31_536_000)),
        ],
        crate::web_vitals::WEB_VITAL_EVENT => &[
            ("metric", Field::Enum(&crate::web_vitals::METRICS)),
            ("value", Field::Number(0.0, 600_000.0)),
        ],
        _ => return None,
    })
}

fn clip(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// Server-side counterpart of the tracker's `sanitizeErrorMessage`.
pub fn sanitize_error_message(message: &str) -> String {
    match message {
        "TypeError" | "ReferenceError" | "SyntaxError" | "RangeError" | "URIError"
        | "EvalError" => message.to_owned(),
        _ => "Error".to_owned(),
    }
}

fn safe_path(path: &str) -> &str {
    if path.split('/').any(|part| {
        part.len() > 32
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || [
                "reset", "password", "token", "invite", "verify", "auth", "secret", "magic",
            ]
            .iter()
            .any(|s| part.to_ascii_lowercase().contains(s))
    }) {
        "/"
    } else {
        path
    }
}

/// True when the path has only short, plain segments and none that names a credential flow.
pub(crate) fn is_safe_path(path: &str) -> bool {
    safe_path(path) == path
}

fn clean_field(field: Field, value: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::Value;
    let text = value.as_str();
    match field {
        Field::Url => sanitize_url(text?)
            .ok()
            .and_then(|url| Url::parse(&url).ok())
            .map(|url| {
                Value::from(clip(
                    &format!(
                        "{}{}",
                        url.origin().ascii_serialization(),
                        safe_path(url.path())
                    ),
                    AUTO_EVENT_PROPERTY_MAX_CHARS,
                ))
            }),
        Field::Path => {
            let path = text?.split(['?', '#']).next().unwrap_or_default();
            path.starts_with('/')
                .then(|| Value::from(clip(safe_path(path), AUTO_EVENT_PROPERTY_MAX_CHARS)))
        }
        Field::Text(max) => {
            let trimmed = text?.trim();
            (!trimmed.is_empty()
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
            .then(|| Value::from(clip(trimmed, max)))
        }
        Field::Message => {
            let message = sanitize_error_message(text?);
            (!message.is_empty()).then(|| Value::from(message))
        }
        Field::Int(min, max) => {
            let number = value.as_i64()?;
            (min..=max).contains(&number).then(|| Value::from(number))
        }
        Field::Number(min, max) => {
            let number = value.as_f64().filter(|n| n.is_finite())?;
            if !(min..=max).contains(&number) {
                return None;
            }
            let rounded = (number * 10_000.0).round() / 10_000.0;
            // Whole numbers stay integers so stored JSON matches what the tracker sent.
            Some(if rounded.fract() == 0.0 {
                Value::from(rounded as i64)
            } else {
                Value::from(rounded)
            })
        }
        Field::Enum(allowed) => allowed
            .iter()
            .find(|candidate| Some(**candidate) == text)
            .map(|candidate| Value::from(*candidate)),
    }
}

/// Reduces an automatic event's properties to its allowlist; other events are returned unchanged.
pub fn sanitize_auto_event_properties(
    name: &str,
    properties: serde_json::Value,
) -> serde_json::Value {
    let Some(fields) = auto_event_fields(name) else {
        return properties;
    };
    let mut cleaned = serde_json::Map::new();
    if let Some(object) = properties.as_object() {
        for (key, field) in fields {
            if let Some(value) = object
                .get(*key)
                .and_then(|value| clean_field(*field, value))
            {
                cleaned.insert((*key).to_owned(), value);
            }
        }
    }
    // A vital is only meaningful as a complete, in-range (metric, value) pair.
    if name == crate::web_vitals::WEB_VITAL_EVENT {
        let metric = cleaned.get("metric").and_then(|m| m.as_str());
        let value = cleaned.get("value").and_then(|v| v.as_f64());
        if !matches!((metric, value), (Some(m), Some(v)) if crate::web_vitals::valid(m, v)) {
            cleaned.clear();
        }
    }
    serde_json::Value::Object(cleaned)
}
