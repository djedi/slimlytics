use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteKeyResponse {
    pub write_key: Uuid,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub id: Uuid,
    pub name: String,
    pub domain: String,
    pub timezone: String,
    pub allowed_origins: Vec<String>,
    pub retention_days: i32,
    pub write_key: Uuid,
    pub server_write_key: Uuid,
    /// Sent by the site's first-party proxy to vouch for the visitor IP it forwards.
    pub proxy_key: Uuid,
    pub anti_adblock_server: String,
    pub anti_adblock_js_path: String,
    pub anti_adblock_beacon_path: String,
    /// `initials` or `favicon`.
    pub icon_mode: String,
    /// `#rrggbb` gradient start; `None` uses the automatic per-domain hue.
    pub icon_background: Option<String>,
    pub icon_background_end: Option<String>,
    pub icon_foreground: Option<String>,
    /// When the stored favicon last changed; `None` if none has been fetched.
    pub icon_updated_at: Option<DateTime<Utc>>,
    /// Extra hosts whose referrals are internal navigation; see `internal_referrer_hosts`.
    pub internal_domains: Vec<String>,
    /// Path patterns whose events are never collected; see `path_rules`.
    pub excluded_paths: Vec<String>,
    /// Exact public pages with aggregate heatmaps; empty means off. See `heatmaps`.
    pub heatmap_paths: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureSiteResponse {
    pub created: bool,
    pub site: Site,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteInput {
    pub name: String,
    pub domain: String,
    #[serde(default = "utc")]
    pub timezone: String,
    #[serde(default)]
    #[serde(alias = "allowed_origins")]
    pub allowed_origins: Vec<String>,
    #[serde(default = "retention")]
    #[serde(alias = "retention_days")]
    pub retention_days: i32,
}

#[derive(Debug, Deserialize)]
pub struct InternalDomainsInput {
    pub domains: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ExcludedPathsInput {
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct HeatmapPagesInput {
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteIconInput {
    pub mode: String,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub background_end: Option<String>,
    #[serde(default)]
    pub foreground: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiAdblockInput {
    pub server_type: String,
    pub js_path: String,
    pub beacon_path: String,
}

impl AntiAdblockInput {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !matches!(self.server_type.as_str(), "caddy" | "nginx" | "apache") {
            return Err("unsupported server type");
        }
        if !valid_proxy_path(&self.js_path, true) {
            return Err("invalid JavaScript path");
        }
        if !valid_proxy_path(&self.beacon_path, false) {
            return Err("invalid beacon path");
        }
        if self.js_path == self.beacon_path {
            return Err("proxy paths must be different");
        }
        Ok(())
    }
}

fn valid_proxy_path(value: &str, javascript: bool) -> bool {
    let Some(name) = value.strip_prefix('/') else {
        return false;
    };
    if name.contains('/') || name.len() > 67 {
        return false;
    }
    let stem = if javascript {
        let Some(stem) = name.strip_suffix(".js") else {
            return false;
        };
        stem
    } else {
        name
    };
    let max_stem_len = if javascript { 63 } else { 64 };
    (6..=max_stem_len).contains(&stem.len())
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
}
fn utc() -> String {
    "UTC".into()
}
fn retention() -> i32 {
    365
}

#[derive(Debug, Deserialize)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}
#[derive(Debug, Serialize)]
pub struct TokenResponse {
    pub token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenInput {
    pub name: String,
    pub expires_in_days: Option<i64>,
    #[serde(default = "default_api_scopes")]
    pub scopes: Vec<String>,
    /// The sites this key may reach. Required unless `all_sites` is true.
    pub site_ids: Option<Vec<Uuid>>,
    /// Explicit opt-in to every site the account can access, now and later.
    pub all_sites: Option<bool>,
}
/// New keys are read-only unless write scopes are listed explicitly.
fn default_api_scopes() -> Vec<String> {
    vec!["sites:read".into(), "analytics:read".into()]
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenSummary {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    /// `None` for account-wide keys, including every key created before site selection.
    pub site_ids: Option<Vec<Uuid>>,
    pub all_sites: bool,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenCreated {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub scopes: Vec<String>,
    pub site_ids: Option<Vec<Uuid>>,
    pub all_sites: bool,
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectInput {
    pub event_id: Option<String>,
    #[serde(default = "pageview")]
    pub name: String,
    pub url: String,
    pub referrer: Option<String>,
    pub title: Option<String>,
    pub occurred_at: Option<DateTime<Utc>>,
    #[serde(default = "empty_object")]
    pub properties: Value,
    pub screen_width: Option<u32>,
    pub privacy_control: Option<String>,
    pub tracker_version: Option<String>,
    /// `navigator.webdriver` when true. Not kept as a field: the event is recorded as automated
    /// traffic with `bot_reason='webdriver'`. Optional so trackers older than 1.2.0 keep ingesting.
    #[serde(default)]
    pub webdriver: bool,
}
/// Largest serialized `properties` object an event may carry, from the browser or a server.
pub const MAX_EVENT_PROPERTIES_BYTES: usize = 16 * 1024;

fn pageview() -> String {
    "pageview".into()
}
fn empty_object() -> Value {
    Value::Object(Default::default())
}

/// Optional inclusive date range for goal statistics; both dates or neither.
#[derive(Debug, Deserialize)]
pub struct GoalsQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}
#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Only events with exactly this name (for example `signup`).
    pub name: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionsQuery {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub goal_id: Option<Uuid>,
    pub limit: Option<i64>,
}
#[derive(Debug, Deserialize)]
pub struct RangeQuery {
    pub from: NaiveDate,
    pub to: NaiveDate,
    #[serde(default)]
    pub compare: crate::reporting::Compare,
    /// Honoured by the overview and all-sites summary only; other range endpoints stay human.
    #[serde(default)]
    pub traffic: crate::reporting::TrafficView,
}
#[derive(Debug, Deserialize)]
pub struct ReportQuery {
    pub focus: Option<String>,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub limit: Option<i64>,
    /// Honoured by dimension reports only; other report endpoints stay human.
    #[serde(default)]
    pub traffic: crate::reporting::TrafficView,
}
#[derive(Debug, Deserialize)]
pub struct StreamQuery {
    #[serde(alias = "lastEventId")]
    pub last_event_id: Option<i64>,
    pub token: Option<String>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ReportRow {
    pub value: String,
    pub views: i64,
    pub visitors: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationInput {
    pub occurred_on: NaiveDate,
    pub label: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    pub id: Uuid,
    pub site_id: Uuid,
    pub occurred_on: NaiveDate,
    pub label: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunnelStep {
    pub label: String,
    pub event_name: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunnelInput {
    pub name: String,
    pub steps: Vec<FunnelStep>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSubscriptionInput {
    pub name: String,
    pub webhook_url: String,
    pub frequency: String,
    #[serde(default)]
    pub anomaly_only: bool,
    pub enabled: Option<bool>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ReportSubscription {
    pub id: Uuid,
    pub site_id: Uuid,
    pub name: String,
    pub webhook_url: String,
    pub frequency: String,
    pub anomaly_only: bool,
    pub enabled: bool,
    pub next_run_at: DateTime<Utc>,
    pub last_sent_at: Option<DateTime<Utc>>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ReportDelivery {
    pub id: i64,
    pub status: String,
    pub response_status: Option<i32>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct SearchConsoleCallbackQuery {
    pub code: String,
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct SearchConsoleReportQuery {
    pub from: NaiveDate,
    pub to: NaiveDate,
    #[serde(default = "search_query_dimension")]
    pub dimension: String,
    pub limit: Option<i64>,
}

fn search_query_dimension() -> String {
    "query".into()
}
#[derive(Debug, Serialize)]
pub struct Metric {
    pub current: i64,
    pub previous: i64,
    pub change_percent: Option<f64>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub views: Metric,
    pub visitors: Metric,
    pub sessions: Metric,
    pub events: Metric,
    /// Distinct human visitors with an event in the last five minutes.
    pub current_online: i64,
    pub bounce_rate: f64,
    pub avg_duration_seconds: f64,
    pub trend: Vec<TrendPoint>,
    /// Hour-by-hour traffic for single-day ranges, with the comparison day alongside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hourly: Option<Vec<HourPoint>>,
}

/// One hour of a single-day range and the same local clock hour of its comparison day. A
/// daylight saving day has 23 or 25 of them. The day's own counts are null for hours that
/// have not started yet.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct HourPoint {
    pub hour: i32,
    pub visitors: Option<i64>,
    pub page_views: Option<i64>,
    pub previous_visitors: i64,
    pub previous_page_views: i64,
}

/// One site's card on the all-sites dashboard: the overview metrics it shows, without the
/// sessions and custom-event comparisons only the single-site overview needs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteSummary {
    pub site_id: Uuid,
    pub views: i64,
    pub visitors: Metric,
    pub current_online: i64,
    pub bounce_rate: f64,
    pub avg_duration_seconds: f64,
    pub trend: Vec<TrendPoint>,
    /// Hour-by-hour traffic for single-day ranges, so a card draws the day's shape rather
    /// than a single point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hourly: Option<Vec<HourTotal>>,
    /// Revenue recorded in the period and its comparison window, one entry per currency
    /// (amounts in different currencies are never added together). Empty without revenue.
    pub revenue: Vec<CurrencyRevenue>,
}

/// One currency's revenue on an all-sites card. `currency` is null for revenue sent
/// without a currency code.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyRevenue {
    pub currency: Option<String>,
    pub current: f64,
    pub previous: f64,
}

/// One hour of a single-day range on an all-sites card, without the comparison day: see
/// `HourPoint`. The counts are null for hours that have not started yet.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HourTotal {
    pub hour: i32,
    pub visitors: Option<i64>,
    pub page_views: Option<i64>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    pub date: NaiveDate,
    pub visitors: i64,
    pub page_views: i64,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CollectionHealth {
    pub accepted_total: i64,
    pub rejected_total: i64,
    pub last_accepted_at: Option<DateTime<Utc>>,
    pub last_rejected_at: Option<DateTime<Utc>>,
    pub last_rejection_code: Option<String>,
    pub last_tracker_version: Option<String>,
    /// Whether the current silence is normal for the site's traffic or looks like an outage,
    /// with remedies. Computed per request, not stored.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalInput {
    pub name: String,
    #[serde(alias = "event_name")]
    pub event_name: String,
    #[serde(alias = "path_pattern")]
    pub path_pattern: Option<String>,
}
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: Uuid,
    pub site_id: Uuid,
    pub name: String,
    pub event_name: String,
    pub path_pattern: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GoalWithStats {
    pub id: Uuid,
    pub site_id: Uuid,
    pub name: String,
    pub event_name: String,
    pub path_pattern: Option<String>,
    pub created_at: DateTime<Utc>,
    pub conversions: i64,
    pub conversion_rate: f64,
}
