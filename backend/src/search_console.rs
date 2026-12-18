use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use rand::{rand_core::UnwrapErr, rngs::SysRng, Rng};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

/// Full Search Console access lets Slimlytics add a site's property for the user, and Site
/// Verification lets it verify that property once the user has published the DNS record.
pub const GOOGLE_SCOPES: [&str; 2] = [
    "https://www.googleapis.com/auth/webmasters",
    "https://www.googleapis.com/auth/siteverification",
];

#[derive(Clone)]
pub struct SearchConsoleConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub return_uri: String,
    pub encryption_key: [u8; 32],
}

pub fn oauth_state() -> String {
    let mut value = [0_u8; 32];
    UnwrapErr(SysRng).fill_bytes(&mut value);
    URL_SAFE_NO_PAD.encode(value)
}

pub fn state_hash(state: &str) -> String {
    Sha256::digest(state.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn authorization_url(config: &SearchConsoleConfig, state: &str) -> String {
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").expect("valid URL");
    url.query_pairs_mut()
        .append_pair("client_id", &config.client_id)
        .append_pair("redirect_uri", &config.redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &GOOGLE_SCOPES.join(" "))
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "true")
        .append_pair("state", state);
    url.into()
}

pub fn encrypt_token(key: &[u8; 32], token: &str) -> Result<String, &'static str> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "invalid encryption key")?;
    let mut nonce = [0_u8; 12];
    UnwrapErr(SysRng).fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(&Nonce::from(nonce), token.as_bytes())
        .map_err(|_| "token encryption failed")?;
    let mut payload = nonce.to_vec();
    payload.extend(ciphertext);
    Ok(URL_SAFE_NO_PAD.encode(payload))
}

pub fn decrypt_token(key: &[u8; 32], encrypted: &str) -> Result<String, &'static str> {
    let payload = URL_SAFE_NO_PAD
        .decode(encrypted)
        .map_err(|_| "invalid encrypted token")?;
    if payload.len() <= 12 {
        return Err("invalid encrypted token");
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "invalid encryption key")?;
    let nonce = Nonce::try_from(&payload[..12]).map_err(|_| "invalid encrypted token")?;
    let plaintext = cipher
        .decrypt(&nonce, &payload[12..])
        .map_err(|_| "token decryption failed")?;
    String::from_utf8(plaintext).map_err(|_| "invalid token encoding")
}

pub fn refresh_date_range(now: DateTime<Utc>) -> (NaiveDate, NaiveDate) {
    let to = (now - Duration::days(3)).date_naive();
    (to - Duration::days(27), to)
}

pub fn preferred_property(domain: &str, properties: &[String]) -> Option<String> {
    let domain_property = format!("sc-domain:{domain}");
    if properties.iter().any(|value| value == &domain_property) {
        return Some(domain_property);
    }
    let prefix = format!("https://{domain}/");
    properties.iter().find(|value| *value == &prefix).cloned()
}

/// Property URLs the account can read data for; properties added but not yet verified are skipped.
pub fn verified_property_urls(entries: impl IntoIterator<Item = (String, String)>) -> Vec<String> {
    entries
        .into_iter()
        .filter(|(_, permission)| permission != "siteUnverifiedUser")
        .map(|(url, _)| url)
        .collect()
}

pub fn domain_property(domain: &str) -> String {
    format!("sc-domain:{}", domain.to_ascii_lowercase())
}

pub fn site_resource_url(property: &str) -> String {
    format!(
        "https://www.googleapis.com/webmasters/v3/sites/{}",
        url::form_urlencoded::byte_serialize(property.as_bytes()).collect::<String>()
    )
}

/// Body for Site Verification token and verify requests for a domain property.
pub fn verification_request(domain: &str) -> Value {
    json!({
        "site":{"type":"INET_DOMAIN","identifier":domain.to_ascii_lowercase()},
        "verificationMethod":"DNS_TXT"
    })
}

/// Requested scopes missing from a token's space-separated `scope` grant. Google's consent screen
/// lets users untick individual permissions, so a successful connect can still lack some.
pub fn missing_scopes(granted: &str) -> Vec<&'static str> {
    let granted: Vec<&str> = granted.split_whitespace().collect();
    GOOGLE_SCOPES
        .into_iter()
        .filter(|scope| !granted.contains(scope))
        .collect()
}

/// Explains a 403 from a Google API using the error body's reason, since Google answers both a
/// missing grant and an API disabled in the OAuth client's Cloud project with 403.
pub fn forbidden_message(body: &str) -> String {
    let error: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let error = &error["error"];
    let mut reasons = error["details"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(error["errors"].as_array().into_iter().flatten())
        .filter_map(|detail| detail["reason"].as_str());
    let message = error["message"].as_str().unwrap_or_default();
    if reasons
        .clone()
        .any(|reason| matches!(reason, "SERVICE_DISABLED" | "accessNotConfigured"))
    {
        return format!(
            "A Google API Slimlytics needs is not enabled for its Google Cloud project: {message}"
        );
    }
    if reasons.any(|reason| {
        matches!(
            reason,
            "ACCESS_TOKEN_SCOPE_INSUFFICIENT" | "insufficientPermissions"
        )
    }) {
        return "Google denied permission. Reconnect Search Console and allow every requested permission so Slimlytics can add and verify properties.".into();
    }
    if message.is_empty() {
        "Google denied permission to add or verify this property".into()
    } else {
        format!("Google denied permission: {message}")
    }
}

/// Why a cached search report (Google Search Console or Bing Webmaster Tools) has rows or
/// none, so an empty report is never mistaken for a property with no search traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrationStatus {
    /// This deployment has no OAuth client or API settings for the provider, so nothing
    /// syncs; rows cached before they were removed are still returned.
    NotConfigured,
    /// Nobody connected the provider for this site.
    NotConnected,
    /// Connected, but no verified property matches the site.
    NoProperty,
    /// Connected to a property; the first sync has not completed yet.
    SyncPending,
    /// The most recent sync failed; earlier cached rows may still be returned.
    Error,
    /// At least one sync succeeded and none has failed since; dates outside the synced
    /// windows may still have no cached rows.
    Ok,
}

impl IntegrationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::NotConnected => "not_connected",
            Self::NoProperty => "no_property",
            Self::SyncPending => "sync_pending",
            Self::Error => "error",
            Self::Ok => "ok",
        }
    }
}

/// Status of a site's search integration from its stored connection. Without the
/// deployment's settings nothing syncs, so that wins even over a stored connection (whose
/// cached rows are still served).
pub fn integration_status(
    configured: bool,
    connected: bool,
    has_property: bool,
    synced: bool,
    has_error: bool,
) -> IntegrationStatus {
    match (connected, has_property, synced, has_error) {
        _ if !configured => IntegrationStatus::NotConfigured,
        (false, ..) => IntegrationStatus::NotConnected,
        (true, false, ..) => IntegrationStatus::NoProperty,
        (true, true, _, true) => IntegrationStatus::Error,
        (true, true, false, false) => IntegrationStatus::SyncPending,
        (true, true, true, false) => IntegrationStatus::Ok,
    }
}
