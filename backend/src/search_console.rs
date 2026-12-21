use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use rand::{rand_core::UnwrapErr, rngs::SysRng, Rng};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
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

pub use crate::search_landings::{
    landing_path, search_landings, LandingInputs, LandingThresholds, OrganicLanding, QueryPage,
};

/// Which search engine a set of cached rows came from. Engines are analysed separately and never
/// summed: their positions, CTRs and reporting buckets are not comparable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SeoSource {
    Google,
    Bing,
}

/// Whether a cached row is a search query or a landing page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeoKind {
    Query,
    Page,
}

/// One cached search row for a query or page on one date (Search Console: a day; Bing: the day
/// its reporting bucket starts).
#[derive(Clone, Debug)]
pub struct SeoMetric {
    pub kind: SeoKind,
    pub date: NaiveDate,
    pub value: String,
    pub clicks: f64,
    pub impressions: f64,
    /// Average position over `ranked_impressions`; `None` when nothing was ranked.
    pub position: Option<f64>,
    pub ranked_impressions: f64,
}

/// Sample floors and rule thresholds. They are returned with every report so each finding can be
/// read against the evidence it had to meet.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeoThresholds {
    /// Impressions a query needs in the current period to be a quick win or a rising query.
    pub min_impressions: f64,
    /// Clicks a page needs in the previous period before its decline is judged.
    pub min_previous_clicks: f64,
    /// Impressions a page needs in the previous period to be called inactive now.
    pub min_previous_impressions: f64,
    /// Share of days each period must have synced data for before periods are compared.
    pub min_coverage: f64,
    pub min_position: f64,
    pub max_position: f64,
    /// Growth in impressions per covered day for a query to count as rising (0.5 = +50%).
    pub rising_growth: f64,
    /// Drop in clicks per covered day, in both halves of the current period, to count as decay.
    pub decay_drop: f64,
    /// Most findings returned per list.
    pub limit: usize,
}

impl Default for SeoThresholds {
    fn default() -> Self {
        Self {
            min_impressions: 100.0,
            min_previous_clicks: 20.0,
            min_previous_impressions: 50.0,
            min_coverage: 0.8,
            min_position: 4.0,
            max_position: 15.0,
            rising_growth: 0.5,
            decay_drop: 0.3,
            limit: 25,
        }
    }
}

/// The matched comparison window: the same number of days immediately before `from..=to`.
pub fn previous_period(from: NaiveDate, to: NaiveDate) -> (NaiveDate, NaiveDate) {
    let days = (to - from).num_days() + 1;
    (from - Duration::days(days), from - Duration::days(1))
}

/// The benchmark CTR for positions 1–20 that [`expected_ctr`] interpolates; reports return it so
/// every estimate's assumption is visible.
pub const CTR_CURVE: [f64; 20] = [
    0.28, 0.155, 0.10, 0.07, 0.05, 0.04, 0.03, 0.025, 0.02, 0.018, 0.012, 0.011, 0.010, 0.009,
    0.008, 0.007, 0.0065, 0.006, 0.0055, 0.005,
];

/// Typical organic click-through rate at a position (positions 1–20, linearly interpolated;
/// deeper positions use the position-20 rate). A benchmark curve, not a promise: it ranks how far
/// a query's CTR is below what its position usually earns.
pub fn expected_ctr(position: f64) -> f64 {
    const CURVE: [f64; 20] = CTR_CURVE;
    let position = position.clamp(1.0, CURVE.len() as f64);
    let index = position.floor() as usize - 1;
    let Some(next) = CURVE.get(index + 1) else {
        return CURVE[index];
    };
    CURVE[index] + (next - CURVE[index]) * (position - position.floor())
}

#[derive(Default)]
struct Totals {
    clicks: f64,
    impressions: f64,
    weighted_position: f64,
    ranked_impressions: f64,
    first_half_clicks: Option<f64>,
    second_half_clicks: Option<f64>,
    last_seen: Option<NaiveDate>,
}

impl Totals {
    fn position(&self) -> Option<f64> {
        (self.ranked_impressions > 0.0).then(|| self.weighted_position / self.ranked_impressions)
    }
}

fn covered_days(covered: &BTreeSet<NaiveDate>, from: NaiveDate, to: NaiveDate) -> usize {
    if to < from {
        return 0;
    }
    covered.range(from..=to).count()
}

/// `total` per covered day, or `None` when the engine has no row or no covered day for it.
fn rate(total: Option<f64>, days: usize) -> Option<f64> {
    total.filter(|_| days > 0).map(|total| total / days as f64)
}

pub(crate) fn check(reason: Option<&str>) -> Value {
    match reason {
        None => json!({"evaluated": true}),
        Some(reason) => json!({"evaluated": false, "reason": reason}),
    }
}

/// Finds SEO quick wins, rising queries, sustained page decay and inactive pages in one engine's
/// cached rows for `from..=to`, compared with the matched previous period.
///
/// `covered` holds the dates the engine has synced data for (Search Console: days with any row;
/// Bing: days with a site total). Rates are per covered day, so a sync gap is never read as a
/// drop, and comparisons are withheld unless both periods meet `min_coverage`. A query or page
/// with no row in a period is reported as `null` ("not reported"), never as zero.
pub fn seo_opportunities(
    source: SeoSource,
    connected: bool,
    metrics: &[SeoMetric],
    covered: &BTreeSet<NaiveDate>,
    from: NaiveDate,
    to: NaiveDate,
    thresholds: &SeoThresholds,
) -> Value {
    let (previous_from, previous_to) = previous_period(from, to);
    let days = ((to - from).num_days() + 1).max(0) as usize;
    let middle = from + Duration::days((days / 2) as i64);
    let current_days = covered_days(covered, from, to);
    let previous_days = covered_days(covered, previous_from, previous_to);
    let first_half_days = covered_days(covered, from, middle - Duration::days(1));
    let second_half_days = covered_days(covered, middle, to);
    let ratio = |covered: usize| {
        if days == 0 {
            0.0
        } else {
            covered as f64 / days as f64
        }
    };
    let comparable = connected
        && current_days > 0
        && ratio(current_days) >= thresholds.min_coverage
        && ratio(previous_days) >= thresholds.min_coverage;

    let mut current: HashMap<(SeoKind, &str), Totals> = HashMap::new();
    let mut previous: HashMap<(SeoKind, &str), Totals> = HashMap::new();
    for metric in metrics.iter().filter(|metric| !metric.value.is_empty()) {
        let in_current = (from..=to).contains(&metric.date);
        let in_previous = (previous_from..=previous_to).contains(&metric.date);
        let totals = if in_current {
            current.entry((metric.kind, &metric.value)).or_default()
        } else if in_previous {
            previous.entry((metric.kind, &metric.value)).or_default()
        } else {
            continue;
        };
        totals.clicks += metric.clicks;
        totals.impressions += metric.impressions;
        if let Some(position) = metric.position.filter(|_| metric.ranked_impressions > 0.0) {
            totals.weighted_position += position * metric.ranked_impressions;
            totals.ranked_impressions += metric.ranked_impressions;
        }
        totals.last_seen = totals.last_seen.max(Some(metric.date));
        if in_current {
            let half = if metric.date < middle {
                &mut totals.first_half_clicks
            } else {
                &mut totals.second_half_clicks
            };
            *half = Some(half.unwrap_or(0.0) + metric.clicks);
        }
    }

    let current_reason = if !connected {
        Some("notConnected")
    } else if current_days == 0 {
        Some("noData")
    } else {
        None
    };
    let comparison_reason = current_reason.or((!comparable).then_some("insufficientCoverage"));
    let has = |rows: &HashMap<(SeoKind, &str), Totals>, kind| rows.keys().any(|key| key.0 == kind);
    let query_reason = current_reason.or((!has(&current, SeoKind::Query)).then_some("noData"));
    let missing =
        |kind| (!has(&current, kind) || !has(&previous, kind)).then_some("missingDimension");
    let rising_reason = comparison_reason.or(missing(SeoKind::Query));
    let page_reason = comparison_reason.or(missing(SeoKind::Page));

    let mut quick_wins = Vec::new();
    if current_reason.is_none() {
        for ((kind, query), totals) in &current {
            let Some(position) = totals.position() else {
                continue;
            };
            if *kind != SeoKind::Query
                || totals.ranked_impressions < thresholds.min_impressions
                || !(thresholds.min_position..=thresholds.max_position).contains(&position)
            {
                continue;
            }
            let ctr = totals.clicks / totals.impressions;
            let expected = expected_ctr(position);
            let gap = expected - ctr;
            if gap <= 0.0 {
                continue;
            }
            quick_wins.push(json!({
                "query": query,
                "clicks": totals.clicks,
                "impressions": totals.impressions,
                "ctr": ctr,
                "position": position,
                "expectedCtr": expected,
                "ctrGap": gap,
                "potentialClicks": gap * totals.impressions,
                "evidence": {
                    "coveredDays": current_days,
                    "rankedImpressions": totals.ranked_impressions,
                },
            }));
        }
    }

    let mut rising = Vec::new();
    let mut decaying = Vec::new();
    let mut inactive = Vec::new();
    if rising_reason.is_none() {
        for ((kind, query), now) in &current {
            if *kind != SeoKind::Query || now.impressions < thresholds.min_impressions {
                continue;
            }
            let per_day = now.impressions / current_days as f64;
            let before = previous.get(&(SeoKind::Query, *query));
            let previous_per_day = rate(before.map(|before| before.impressions), previous_days);
            let growth = previous_per_day
                .filter(|rate| *rate > 0.0)
                .map(|previous| per_day / previous - 1.0);
            if before.is_some() && growth.is_none_or(|growth| growth < thresholds.rising_growth) {
                continue;
            }
            rising.push(json!({
                "query": query,
                "impressions": now.impressions,
                "previousImpressions": before.map(|before| before.impressions),
                "impressionsPerDay": per_day,
                "previousImpressionsPerDay": previous_per_day,
                "growth": growth,
                "previouslyReported": before.is_some(),
                "clicks": now.clicks,
                "previousClicks": before.map(|before| before.clicks),
                "position": now.position(),
                "previousPosition": before.and_then(Totals::position),
                "increasePerDay": previous_per_day.map(|before| per_day - before),
            }));
        }
    }
    if page_reason.is_none() {
        for ((kind, page), before) in &previous {
            if *kind != SeoKind::Page {
                continue;
            }
            match current.get(&(SeoKind::Page, *page)) {
                Some(now) if before.clicks >= thresholds.min_previous_clicks => {
                    let previous_per_day = before.clicks / previous_days as f64;
                    let per_day = now.clicks / current_days as f64;
                    let ceiling = previous_per_day * (1.0 - thresholds.decay_drop);
                    let first = rate(now.first_half_clicks, first_half_days);
                    let second = rate(now.second_half_clicks, second_half_days);
                    let sustained = [first, second]
                        .iter()
                        .all(|half| half.is_some_and(|half| half <= ceiling));
                    if !sustained || per_day > ceiling {
                        continue;
                    }
                    decaying.push(json!({
                        "page": page,
                        "clicks": now.clicks,
                        "previousClicks": before.clicks,
                        "clicksPerDay": per_day,
                        "previousClicksPerDay": previous_per_day,
                        "change": per_day / previous_per_day - 1.0,
                        "firstHalfClicksPerDay": first,
                        "secondHalfClicksPerDay": second,
                        "impressions": now.impressions,
                        "previousImpressions": before.impressions,
                        "position": now.position(),
                        "previousPosition": before.position(),
                        "lostClicksPerDay": previous_per_day - per_day,
                    }));
                }
                None if before.impressions >= thresholds.min_previous_impressions => {
                    inactive.push(json!({
                        "page": page,
                        "impressions": Value::Null,
                        "clicks": Value::Null,
                        "previousImpressions": before.impressions,
                        "previousClicks": before.clicks,
                        "previousPosition": before.position(),
                        "lastSeen": before.last_seen.map(|date| date.to_string()),
                    }));
                }
                _ => {}
            }
        }
    }

    let by = |key: &'static str| {
        move |a: &Value, b: &Value| {
            let score = |item: &Value| item[key].as_f64().unwrap_or(f64::NEG_INFINITY);
            let name = |item: &Value| {
                item["query"]
                    .as_str()
                    .or(item["page"].as_str())
                    .unwrap_or_default()
                    .to_owned()
            };
            score(b)
                .total_cmp(&score(a))
                .then_with(|| name(a).cmp(&name(b)))
        }
    };
    quick_wins.sort_by(by("potentialClicks"));
    rising.sort_by(by("increasePerDay"));
    decaying.sort_by(by("lostClicksPerDay"));
    inactive.sort_by(by("previousImpressions"));
    for list in [&mut quick_wins, &mut rising, &mut decaying, &mut inactive] {
        list.truncate(thresholds.limit);
    }

    let comparison = check(page_reason);
    json!({
        "source": source,
        "connected": connected,
        "comparable": comparable,
        "coverage": {
            "current": {"from": from, "to": to, "days": days, "coveredDays": current_days,
                        "ratio": ratio(current_days)},
            "previous": {"from": previous_from, "to": previous_to, "days": days,
                         "coveredDays": previous_days, "ratio": ratio(previous_days)},
        },
        "thresholds": thresholds,
        "checks": {
            "quickWins": check(query_reason),
            "risingQueries": check(rising_reason),
            "decayingPages": comparison.clone(),
            "inactivePages": comparison,
        },
        "quickWins": quick_wins,
        "risingQueries": rising,
        "decayingPages": decaying,
        "inactivePages": inactive,
    })
}
