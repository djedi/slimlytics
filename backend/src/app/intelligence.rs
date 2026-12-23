//! Compact portfolio intelligence (#150): nine read-only questions about every site a caller can
//! see, answered with one envelope over the REST API (`GET /api/portfolio/intelligence/{tool}`),
//! MCP (`tools/call`) and the CLI (`slimlytics portfolio …`).
//!
//! Nothing here measures anything new. Each tool composes an existing report (attention, SEO
//! opportunities, collection health, AI visibility, weekly briefing) so the answers match the
//! dashboard. Every response carries the same envelope: bounded `items` (`limit`, at most
//! [`MAX_LIMIT`]) with evidence and links, `coverage` saying which sites were and were not
//! judged, and a summary of the caller's own firing alerts for the same sites.
//!
//! Scope checks are identical on every transport: an API token or MCP grant needs
//! `analytics:read`, and only sites the caller is a member of are read. Naming a site the caller
//! cannot see is "not found", never a hint that it exists.
use super::*;
use crate::attention::Sort;

pub(super) const TOOLS: [&str; 9] = [
    "portfolio_overview",
    "portfolio_attention",
    "seo_opportunities",
    "content_decay",
    "traffic_changes",
    "conversion_opportunities",
    "tracking_health",
    "ai_visibility",
    "weekly_briefing",
];

pub(super) const MAX_LIMIT: i64 = 50;
const DEFAULT_LIMIT: i64 = 10;
/// Sites given explicitly per request.
const MAX_SITE_IDS: usize = 200;
/// Sites read per request by the per-site tools; the rest are reported as `notChecked`.
const MAX_SITES: usize = 50;
const MAX_ALERTS: i64 = 10;

/// Attention findings each tool is made of.
const TRAFFIC_KINDS: [&str; 3] = ["unusualTraffic", "newReferral", "aiReferralChange"];
const DECAY_KINDS: [&str; 1] = ["organicDecline"];
const CONVERSION_KINDS: [&str; 1] = ["deviceConversionDrop"];

/// Goal completions in the earlier period before a decline is judged, and the relative drop.
const MIN_PREVIOUS_COMPLETIONS: i64 = 5;
const GOAL_DROP: f64 = 0.4;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/portfolio/intelligence/{tool}", get(api))
}

pub(super) fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name)
}

fn description(tool: &str) -> &'static str {
    match tool {
        "portfolio_overview" => "Visitors and page views for every site you can see over the last 7, 14 or 28 complete days, compared with the period before, with each site's firing alerts.",
        "portfolio_attention" => "Ranked problems and opportunities across your sites (tracking outages, unusual traffic, new referrals, declining organic pages, device conversion drops, AI referral changes), each with evidence, a recommendation and a link.",
        "seo_opportunities" => "Search Console and Bing quick wins (queries ranking 4-20 with a click-through gap) and rising queries across your sites, ranked by estimated potential clicks per covered day. Sites without a connected search engine are listed in coverage.",
        "content_decay" => "Pages losing traffic across your sites: declining organic landing pages from first-party analytics and decaying or inactive pages from Search Console and Bing, ranked by traffic lost.",
        "traffic_changes" => "Significant site-wide traffic changes, new referring sites and AI assistant referral changes across your sites.",
        "conversion_opportunities" => "Conversion problems across your sites: device conversion-rate drops and goals whose completions fell sharply or stopped.",
        "tracking_health" => "Live collection health for each site, outages and delays first, with the last accepted event, rejections and remedies.",
        "ai_visibility" => "Human visits referred by AI assistants per site, compared with the period before and with traditional search, with the leading assistants and their crawl counts. Referrals and crawls are signals, not proof of citation.",
        "weekly_briefing" => "The weekly briefing as structured data: last complete week's visitors, page views, AI visitors, records, tracking issues and SEO actions per site, plus the headline action.",
        _ => "",
    }
}

/// MCP tool definitions; every tool shares one bounded, read-only input schema.
pub(super) fn mcp_tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|tool| {
            json!({
                "name": tool,
                "description": description(tool),
                "inputSchema": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "days": {"type": "integer", "enum": [7, 14, 28], "default": 7,
                                 "description": "Complete days in each site's timezone, compared with the same length before. weekly_briefing always uses the last complete week."},
                        "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": DEFAULT_LIMIT,
                                  "description": "Maximum items returned; totalItems and truncated report the rest."},
                        "siteIds": {"type": "array", "minItems": 1, "maxItems": MAX_SITE_IDS,
                                    "items": {"type": "string", "format": "uuid"},
                                    "description": "Only these sites (default: every site you can see)."}
                    }
                },
                "outputSchema": {
                    "type": "object",
                    "required": ["tool", "schemaVersion", "generatedAt", "period", "coverage", "alerts", "items", "totalItems", "truncated"],
                    "properties": {
                        "tool": {"type": "string"},
                        "schemaVersion": {"type": "integer"},
                        "generatedAt": {"type": "string"},
                        "period": {"type": "object"},
                        "coverage": {"type": "object"},
                        "alerts": {"type": "object"},
                        "items": {"type": "array"},
                        "totalItems": {"type": "integer"},
                        "truncated": {"type": "boolean"}
                    }
                },
                "annotations": {"readOnlyHint": true, "idempotentHint": true}
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Params {
    pub days: i64,
    pub limit: usize,
    pub sites: Option<Vec<Uuid>>,
}

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.into())
}

/// Validates tool arguments. The API's query string is converted to the same JSON shape first,
/// so both transports accept and reject exactly the same inputs.
pub(super) fn parse_params(arguments: &Value) -> Result<Params, ApiError> {
    let object = match arguments {
        Value::Null => return parse_params(&json!({})),
        Value::Object(object) => object,
        _ => return Err(bad("arguments must be an object")),
    };
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "days" | "limit" | "siteIds"))
    {
        return Err(ApiError::BadRequest(format!("unknown argument {key}")));
    }
    let days = match object.get("days") {
        None => 7,
        Some(value) => value
            .as_i64()
            .filter(|days| [7, 14, 28].contains(days))
            .ok_or_else(|| bad("days must be 7, 14 or 28"))?,
    };
    let limit = match object.get("limit") {
        None => DEFAULT_LIMIT,
        Some(value) => value
            .as_i64()
            .filter(|limit| (1..=MAX_LIMIT).contains(limit))
            .ok_or_else(|| bad("limit must be an integer from 1 to 50"))?,
    } as usize;
    let sites = match object.get("siteIds") {
        None => None,
        Some(Value::Array(values)) => {
            if values.is_empty() || values.len() > MAX_SITE_IDS {
                return Err(bad("siteIds must list 1 to 200 site IDs"));
            }
            let mut ids = values
                .iter()
                .map(|value| value.as_str().and_then(|id| Uuid::parse_str(id).ok()))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| bad("invalid siteIds"))?;
            ids.sort();
            ids.dedup();
            Some(ids)
        }
        Some(_) => return Err(bad("siteIds must be an array of site IDs")),
    };
    Ok(Params { days, limit, sites })
}

/// The API query string as tool arguments: `days` and `limit` must be integers, `siteIds` is
/// comma-separated.
pub(super) fn query_arguments(query: &HashMap<String, String>) -> Result<Value, ApiError> {
    let mut arguments = serde_json::Map::new();
    for (key, value) in query {
        let parsed = match key.as_str() {
            "days" | "limit" => json!(value
                .parse::<i64>()
                .map_err(|_| ApiError::BadRequest(format!("{key} must be an integer")))?),
            "siteIds" => json!(value.split(',').map(str::trim).collect::<Vec<_>>()),
            _ => return Err(ApiError::BadRequest(format!("unknown parameter {key}"))),
        };
        arguments.insert(key.clone(), parsed);
    }
    Ok(Value::Object(arguments))
}

async fn api(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(tool): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    if !is_tool(&tool) {
        return Err(ApiError::NotFound);
    }
    let arguments = query_arguments(&query)?;
    Ok(Json(run(&state, user, &tool, &arguments).await?))
}

/// One site in scope, with when its retained history starts.
#[derive(Clone)]
struct ScopeSite {
    id: Uuid,
    name: String,
    timezone: String,
    retained: DateTime<Utc>,
}

/// The last `days` complete local days of a site and the same length before, as attention uses.
struct Window {
    from: NaiveDate,
    to: NaiveDate,
    /// (start of current, end, start of previous).
    bounds: (DateTime<Utc>, DateTime<Utc>, DateTime<Utc>),
    full_history: bool,
}

impl ScopeSite {
    fn window(&self, days: i64, now: DateTime<Utc>) -> Option<Window> {
        let tz = self.timezone.parse::<chrono_tz::Tz>().ok()?;
        let today = now.with_timezone(&tz).date_naive();
        let from = today - ChronoDuration::days(days);
        let to = today - ChronoDuration::days(1);
        let bounds = date_bounds(from, to, &self.timezone).ok()?;
        Some(Window {
            from,
            to,
            bounds,
            full_history: self.retained <= bounds.2,
        })
    }
}

/// The caller's member sites, narrowed to `only`. Any requested site the caller is not a member
/// of (or that does not exist) makes the whole request "not found".
async fn scope(
    pool: &PgPool,
    user: Uuid,
    only: Option<&[Uuid]>,
) -> Result<Vec<ScopeSite>, ApiError> {
    let rows: Vec<(Uuid, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT s.id, s.name, s.timezone, \
           GREATEST(s.created_at, s.tracking_history_start, \
             now() - make_interval(days => s.retention_days)) \
         FROM sites s JOIN site_memberships m ON m.site_id=s.id \
         WHERE m.user_id=$1 AND ($2::uuid[] IS NULL OR s.id=ANY($2)) \
         ORDER BY lower(s.name), s.id",
    )
    .bind(user)
    .bind(only)
    .fetch_all(pool)
    .await?;
    if only.is_some_and(|ids| ids.len() != rows.len()) {
        return Err(ApiError::NotFound);
    }
    Ok(rows
        .into_iter()
        .map(|(id, name, timezone, retained)| ScopeSite {
            id,
            name,
            timezone,
            retained,
        })
        .collect())
}

fn partial(site: &ScopeSite, reason: &str) -> Value {
    json!({"siteId": site.id, "siteName": site.name, "reason": reason})
}

/// Links to the dashboard panel and the API report an item's evidence comes from.
fn links(
    public_url: &str,
    site: Uuid,
    view: &str,
    range: Option<(NaiveDate, NaiveDate)>,
    api: String,
) -> Value {
    let dashboard = match range {
        Some((from, to)) => format!("{public_url}/app/{site}/{view}?from={from}&to={to}"),
        None => format!("{public_url}/app/{site}/{view}"),
    };
    json!({"dashboard": dashboard, "api": api})
}

fn change(current: i64, previous: Option<i64>) -> Option<f64> {
    previous
        .filter(|previous| *previous > 0)
        .map(|previous| ((current - previous) as f64 * 1000.0 / previous as f64).round() / 10.0)
}

/// The caller's own firing alert rules and unread notifications for the sites in scope.
async fn alert_summary(pool: &PgPool, user: Uuid, sites: &[Uuid]) -> Result<Value, ApiError> {
    type Row = (
        Uuid,
        String,
        String,
        Option<String>,
        Option<f64>,
        Option<DateTime<Utc>>,
    );
    let firing: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_rules r JOIN alert_states st ON st.rule_id=r.id \
         WHERE r.user_id=$1 AND r.enabled AND st.status='firing' AND r.site_id=ANY($2)",
    )
    .bind(user)
    .bind(sites)
    .fetch_one(pool)
    .await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.site_id, s.name, r.kind, st.subject, st.last_value, st.last_triggered_at \
         FROM alert_rules r JOIN alert_states st ON st.rule_id=r.id JOIN sites s ON s.id=r.site_id \
         WHERE r.user_id=$1 AND r.enabled AND st.status='firing' AND r.site_id=ANY($2) \
         ORDER BY st.last_triggered_at DESC NULLS LAST, r.id LIMIT $3",
    )
    .bind(user)
    .bind(sites)
    .bind(MAX_ALERTS)
    .fetch_all(pool)
    .await?;
    // Same definition as the notification centre, limited to the sites in scope.
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_notifications n \
         JOIN site_memberships m ON m.site_id=n.site_id AND m.user_id=n.user_id \
         WHERE n.user_id=$1 AND n.read_at IS NULL AND n.site_id=ANY($2)",
    )
    .bind(user)
    .bind(sites)
    .fetch_one(pool)
    .await?;
    Ok(json!({
        "firing": firing,
        "unread": unread,
        "items": rows.into_iter().map(|(site, name, kind, subject, value, since)| json!({
            "siteId": site, "siteName": name, "kind": kind, "subject": subject,
            "value": value, "since": since,
        })).collect::<Vec<_>>(),
    }))
}

/// What a tool computed, before the shared envelope is added.
struct Answer {
    items: Vec<Value>,
    checked: usize,
    partial: Vec<Value>,
    period: Value,
    extra: Option<(&'static str, Value)>,
}

/// Sorts nothing: `items` must already be in the order the tool ranks them.
pub(super) fn bounded(mut items: Vec<Value>, limit: usize) -> (Vec<Value>, usize, bool) {
    let total = items.len();
    items.truncate(limit);
    (items, total, total > limit)
}

pub(super) async fn run(
    state: &AppState,
    user: Uuid,
    tool: &str,
    arguments: &Value,
) -> Result<Value, ApiError> {
    if !is_tool(tool) {
        return Err(bad("unknown tool"));
    }
    let params = parse_params(arguments)?;
    let sites = scope(&state.pool, user, params.sites.as_deref()).await?;
    let ids: Vec<Uuid> = sites.iter().map(|site| site.id).collect();
    let now = Utc::now();
    let answer = match tool {
        "portfolio_overview" => overview(state, user, &sites, params.days, now).await?,
        "portfolio_attention" => attention(state, user, &ids, params.days, None).await?,
        "traffic_changes" => {
            attention(state, user, &ids, params.days, Some(&TRAFFIC_KINDS)).await?
        }
        "content_decay" => content_decay(state, user, &sites, &ids, params.days, now).await?,
        "conversion_opportunities" => {
            conversions(state, user, &sites, &ids, params.days, now).await?
        }
        "seo_opportunities" => seo(state, &sites, params.days, now, false).await?,
        "tracking_health" => tracking_health(state, &sites).await?,
        "ai_visibility" => ai_visibility(state, &sites, params.days, now).await?,
        "weekly_briefing" => weekly_briefing(state, user, &sites, now).await?,
        _ => return Err(bad("unknown tool")),
    };
    let alerts = alert_summary(&state.pool, user, &ids).await?;
    let (items, total, truncated) = bounded(answer.items, params.limit);
    let mut period = answer.period;
    period["days"] = json!(if tool == "weekly_briefing" {
        7
    } else {
        params.days
    });
    let (partial, partial_count, partial_truncated) = bounded(answer.partial, MAX_SITES);
    let mut value = json!({
        "tool": tool,
        "schemaVersion": 1,
        "generatedAt": now,
        "period": period,
        "coverage": {
            "sitesInScope": sites.len(),
            "sitesChecked": answer.checked,
            "partial": partial, "partialCount": partial_count, "partialTruncated": partial_truncated,
        },
        "alerts": alerts,
        "items": items,
        "totalItems": total,
        "truncated": truncated,
    });
    if let Some((key, extra)) = answer.extra {
        value[key] = extra;
    }
    Ok(value)
}

fn rolling_period(days: i64) -> Value {
    json!({
        "days": days,
        "description": format!(
            "The last {days} complete days in each site's timezone, compared with the {days} days before."
        ),
    })
}

/// Per-site loop guard: at most [`MAX_SITES`] are read, the rest are `notChecked`.
fn checked_sites<'a>(sites: &'a [ScopeSite], partial: &mut Vec<Value>) -> &'a [ScopeSite] {
    for site in sites.iter().skip(MAX_SITES) {
        partial.push(self::partial(site, "notChecked"));
    }
    &sites[..sites.len().min(MAX_SITES)]
}

async fn overview(
    state: &AppState,
    user: Uuid,
    sites: &[ScopeSite],
    days: i64,
    now: DateTime<Utc>,
) -> Result<Answer, ApiError> {
    let mut partial = vec![];
    let checked = checked_sites(sites, &mut partial);
    let ids: Vec<Uuid> = checked.iter().map(|site| site.id).collect();
    let firing: HashMap<Uuid, i64> = sqlx::query_as::<_, (Uuid, i64)>(
        "SELECT r.site_id, count(*) FROM alert_rules r JOIN alert_states st ON st.rule_id=r.id \
         WHERE r.user_id=$1 AND r.enabled AND st.status='firing' AND r.site_id=ANY($2) \
         GROUP BY r.site_id",
    )
    .bind(user)
    .bind(&ids)
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .collect();
    let mut items = vec![];
    for site in checked {
        let Some(window) = site.window(days, now) else {
            partial.push(self::partial(site, "unavailable"));
            continue;
        };
        let (split, end, start) = window.bounds;
        let counts: Result<(i64, i64, i64, i64), _> = sqlx::query_as(
            "SELECT count(DISTINCT visitor_id) FILTER (WHERE occurred_at >= $2), \
               count(*) FILTER (WHERE occurred_at >= $2 AND event_name='pageview'), \
               count(DISTINCT visitor_id) FILTER (WHERE occurred_at < $2), \
               count(*) FILTER (WHERE occurred_at < $2 AND event_name='pageview') \
             FROM events WHERE site_id=$1 AND traffic_class='human' \
               AND occurred_at >= $3 AND occurred_at < $4",
        )
        .bind(site.id)
        .bind(split)
        .bind(start)
        .bind(end)
        .fetch_one(&state.pool)
        .await;
        let Ok((visitors, views, previous_visitors, previous_views)) = counts else {
            partial.push(self::partial(site, "unavailable"));
            continue;
        };
        if !window.full_history {
            partial.push(self::partial(site, "shortHistory"));
        }
        let previous = |value: i64| window.full_history.then_some(value);
        items.push(json!({
            "siteId": site.id,
            "siteName": site.name,
            "visitors": visitors,
            "previousVisitors": previous(previous_visitors),
            "visitorChange": change(visitors, previous(previous_visitors)),
            "pageViews": views,
            "previousPageViews": previous(previous_views),
            "pageViewChange": change(views, previous(previous_views)),
            "firingAlerts": firing.get(&site.id).copied().unwrap_or_default(),
            "from": window.from,
            "to": window.to,
            "links": links(&state.public_url, site.id, "overview", Some((window.from, window.to)),
                format!("/api/sites/{}/overview?from={}&to={}", site.id, window.from, window.to)),
        }));
    }
    sort_by_number(&mut items, "visitors");
    Ok(Answer {
        checked: checked.len(),
        items,
        partial,
        period: rolling_period(days),
        extra: None,
    })
}

/// Largest first, ties by site name then id so the order is stable across transports.
fn sort_by_number(items: &mut [Value], key: &str) {
    items.sort_by(|a, b| {
        let number = |item: &Value| item[key].as_f64().unwrap_or(f64::NEG_INFINITY);
        let name = |item: &Value| {
            (
                item["siteName"].as_str().unwrap_or_default().to_lowercase(),
                item["siteId"].as_str().unwrap_or_default().to_owned(),
            )
        };
        number(b)
            .total_cmp(&number(a))
            .then_with(|| name(a).cmp(&name(b)))
    });
}

/// Percent-encodes everything but unreserved characters, for a query value.
fn percent_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// An attention finding as an intelligence item: the finding itself plus links.
fn attention_item(public_url: &str, days: i64, mut finding: Value) -> Value {
    let site = finding["siteId"]
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .unwrap_or_default();
    let view = finding["link"]["view"]
        .as_str()
        .unwrap_or("overview")
        .to_owned();
    let range = finding["link"]["from"]
        .as_str()
        .zip(finding["link"]["to"].as_str())
        .and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)));
    let mut links = links(
        public_url,
        site,
        &view,
        range,
        format!("/api/portfolio/attention?days={days}"),
    );
    if let (Some(dimension), Some(value)) = (
        finding["link"]["filter"]["dimension"].as_str(),
        finding["link"]["filter"]["value"].as_str(),
    ) {
        let focus = format!("{dimension}:{value}");
        let separator = if range.is_some() { '&' } else { '?' };
        links["dashboard"] = json!(format!(
            "{}{separator}focus={}",
            links["dashboard"].as_str().unwrap_or_default(),
            percent_encode(&focus)
        ));
    }
    finding["source"] = json!("attention");
    finding["links"] = links;
    finding
}

/// Attention findings for the scope, optionally only some kinds, in priority order.
async fn attention_findings(
    state: &AppState,
    user: Uuid,
    ids: &[Uuid],
    days: i64,
    kinds: Option<&[&str]>,
) -> Result<(Vec<Value>, usize, Vec<Value>), ApiError> {
    let report =
        portfolio_routes::attention_report(&state.pool, user, days, Sort::Priority, Some(ids))
            .await?;
    let items = report["findings"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|finding| {
            kinds.is_none_or(|kinds| {
                finding["kind"]
                    .as_str()
                    .is_some_and(|kind| kinds.contains(&kind))
            })
        })
        .map(|finding| attention_item(&state.public_url, days, finding))
        .collect();
    let checked = report["sitesChecked"].as_u64().unwrap_or_default() as usize;
    let partial = report["partial"].as_array().cloned().unwrap_or_default();
    Ok((items, checked, partial))
}

async fn attention(
    state: &AppState,
    user: Uuid,
    ids: &[Uuid],
    days: i64,
    kinds: Option<&[&str]>,
) -> Result<Answer, ApiError> {
    let (items, checked, partial) = attention_findings(state, user, ids, days, kinds).await?;
    Ok(Answer {
        items,
        checked,
        partial,
        period: rolling_period(days),
        extra: None,
    })
}

/// Declining organic landing pages (first-party) and decaying or inactive search pages (Search
/// Console and Bing), ranked by visitors or clicks per day lost.
async fn content_decay(
    state: &AppState,
    user: Uuid,
    sites: &[ScopeSite],
    ids: &[Uuid],
    days: i64,
    now: DateTime<Utc>,
) -> Result<Answer, ApiError> {
    let (mut items, checked, mut partial) =
        attention_findings(state, user, ids, days, Some(&DECAY_KINDS)).await?;
    for item in &mut items {
        item["lost"] = json!(item["opportunity"].as_f64().unwrap_or_default() / days as f64);
    }
    let seo = seo(state, sites, days, now, true).await?;
    items.extend(seo.items);
    merge_partial(&mut partial, seo.partial);
    sort_by_number(&mut items, "lost");
    Ok(Answer {
        items,
        checked: checked.max(seo.checked),
        partial,
        period: rolling_period(days),
        extra: None,
    })
}

/// One entry per site and reason.
fn merge_partial(partial: &mut Vec<Value>, more: Vec<Value>) {
    for entry in more {
        if !partial.contains(&entry) {
            partial.push(entry);
        }
    }
}

/// Rising-query growth is impressions/day, not clicks. Estimate clicks at observed CTR.
fn daily_potential(entry: &Value, covered_days: i64) -> f64 {
    let days = covered_days.max(1) as f64;
    if let Some(total) = entry["potentialClicks"].as_f64() {
        return total / days;
    }
    let clicks = entry["clicks"].as_f64().unwrap_or_default();
    match entry["increasePerDay"].as_f64() {
        Some(gain) => gain * clicks / entry["impressions"].as_f64().unwrap_or_default().max(1.0),
        None => clicks / days, // Newly reported query, no baseline.
    }
}

/// SEO quick wins and rising queries (or, for content decay, decaying and inactive pages) from
/// each connected search engine. Sites with no connected engine are `notConnected`.
async fn seo(
    state: &AppState,
    sites: &[ScopeSite],
    days: i64,
    now: DateTime<Utc>,
    decay: bool,
) -> Result<Answer, ApiError> {
    let mut partial = vec![];
    let checked = checked_sites(sites, &mut partial);
    let mut items = vec![];
    for site in checked {
        let Some(window) = site.window(days, now) else {
            partial.push(self::partial(site, "unavailable"));
            continue;
        };
        let report = match seo_opportunities_value(state, site.id, window.from, window.to).await {
            Ok(report) => report,
            Err(error) => {
                tracing::warn!(site = %site.id, ?error, "seo opportunities failed");
                partial.push(self::partial(site, "unavailable"));
                continue;
            }
        };
        let sources = report["sources"].as_array().cloned().unwrap_or_default();
        if !sources.iter().any(|source| source["connected"] == true) {
            partial.push(self::partial(site, "notConnected"));
            continue;
        }
        let api = format!(
            "/api/sites/{}/reports/seo-opportunities?from={}&to={}",
            site.id, window.from, window.to
        );
        for source in sources.iter().filter(|source| source["connected"] == true) {
            let engine = source["source"].as_str().unwrap_or_default().to_owned();
            let view = if engine == "bing" { "bing" } else { "search" };
            let lists: [(&str, &str, &str, &str); 2] = if decay {
                [
                    ("decayingPages", "searchDecay", "page", "lostClicksPerDay"),
                    ("inactivePages", "searchInactive", "page", "previousClicks"),
                ]
            } else {
                [
                    ("quickWins", "quickWin", "query", "potentialClicks"),
                    ("risingQueries", "risingQuery", "query", "increasePerDay"),
                ]
            };
            if lists
                .iter()
                .any(|(list, ..)| source["checks"][*list]["evaluated"] == false)
            {
                partial.push(json!({"siteId":site.id,"siteName":site.name,"source":engine,"reason":"insufficientSearchData"}));
            }
            for (list, kind, subject, score) in lists {
                for entry in source[list].as_array().into_iter().flatten() {
                    let value = entry[score].as_f64().unwrap_or_default();
                    let mut item = json!({
                        "siteId": site.id,
                        "siteName": site.name,
                        "source": engine,
                        "kind": kind,
                        "subject": entry[subject],
                        "evidence": entry,
                        "links": links(&state.public_url, site.id, view,
                            Some((window.from, window.to)), api.clone()),
                    });
                    // A comparable "size" for ranking across kinds.
                    let key = if decay { "lost" } else { "potential" };
                    // An inactive page lost all its clicks: spread them over the period.
                    let size = if !decay {
                        daily_potential(
                            entry,
                            source["coverage"]["current"]["coveredDays"]
                                .as_i64()
                                .unwrap_or(days),
                        )
                    } else if kind == "searchInactive" {
                        value
                            / source["coverage"]["previous"]["coveredDays"]
                                .as_f64()
                                .unwrap_or(days as f64)
                                .max(1.0)
                    } else {
                        value
                    };
                    item[key] = json!(size);
                    items.push(item);
                }
            }
        }
    }
    sort_by_number(&mut items, if decay { "lost" } else { "potential" });
    Ok(Answer {
        checked: checked.len(),
        items,
        partial,
        period: rolling_period(days),
        extra: None,
    })
}

/// Device conversion-rate drops (attention) and goals whose completions fell sharply or stopped.
async fn conversions(
    state: &AppState,
    user: Uuid,
    sites: &[ScopeSite],
    ids: &[Uuid],
    days: i64,
    now: DateTime<Utc>,
) -> Result<Answer, ApiError> {
    let (mut items, checked, mut partial) =
        attention_findings(state, user, ids, days, Some(&CONVERSION_KINDS)).await?;
    let mut more_partial = vec![];
    for site in checked_sites(sites, &mut more_partial) {
        let Some(window) = site.window(days, now) else {
            more_partial.push(self::partial(site, "unavailable"));
            continue;
        };
        if !window.full_history {
            more_partial.push(self::partial(site, "shortHistory"));
            continue;
        }
        let (split, end, start) = window.bounds;
        let goals: Vec<(Uuid, String, i64, i64)> = match sqlx::query_as(
            "SELECT g.id, g.name, \
               count(e.id) FILTER (WHERE gc.occurred_at >= $2), \
               count(e.id) FILTER (WHERE gc.occurred_at < $2) \
             FROM goals g \
             LEFT JOIN goal_completions gc ON gc.goal_id=g.id AND gc.site_id=$1 \
               AND gc.occurred_at >= $3 AND gc.occurred_at < $4 \
             LEFT JOIN events e ON e.id=gc.event_id AND e.site_id=$1 AND e.traffic_class='human' \
             WHERE g.site_id=$1 GROUP BY g.id, g.name ORDER BY g.name, g.id",
        )
        .bind(site.id)
        .bind(split)
        .bind(start)
        .bind(end)
        .fetch_all(&state.pool)
        .await
        {
            Ok(goals) => goals,
            Err(error) => {
                tracing::warn!(site = %site.id, ?error, "goal changes failed");
                more_partial.push(self::partial(site, "unavailable"));
                continue;
            }
        };
        for (goal, name, current, previous) in goals {
            let Some(kind) = goal_change(current, previous) else {
                continue;
            };
            items.push(json!({
                "siteId": site.id,
                "siteName": site.name,
                "source": "goals",
                "kind": kind,
                "title": if kind == "goalStopped" {
                    format!("{name} had no completions")
                } else {
                    format!("{name} completions fell {}%", change(current, Some(previous)).unwrap_or_default().abs())
                },
                "opportunity": previous - current,
                "evidence": {"goalId": goal, "goal": name, "current": current, "previous": previous,
                             "change": change(current, Some(previous))},
                "recommendation": "Check the pages and tracking that send this goal's event, and recent changes to the sign-up or checkout flow.",
                "links": links(&state.public_url, site.id, "goals", Some((window.from, window.to)),
                    format!("/api/sites/{}/conversions?from={}&to={}&goalId={goal}", site.id, window.from, window.to)),
            }));
        }
    }
    merge_partial(&mut partial, more_partial);
    sort_by_number(&mut items, "opportunity");
    Ok(Answer {
        items,
        checked: checked.max(sites.len().min(MAX_SITES)),
        partial,
        period: rolling_period(days),
        extra: None,
    })
}

/// `goalStopped` when completions went to zero, `goalDecline` for a large drop from enough
/// volume; `None` when the change is noise.
pub(super) fn goal_change(current: i64, previous: i64) -> Option<&'static str> {
    if previous >= MIN_PREVIOUS_COMPLETIONS && current == 0 {
        Some("goalStopped")
    } else if previous >= MIN_PREVIOUS_COMPLETIONS
        && (current as f64) <= previous as f64 * (1.0 - GOAL_DROP)
    {
        Some("goalDecline")
    } else {
        None
    }
}

/// How urgent a cadence state is; lower first.
pub(super) fn health_rank(state: &str) -> u8 {
    match state {
        "outage" => 0,
        "delayed" => 1,
        "noData" => 2,
        "quiet" => 3,
        "healthy" => 4,
        _ => 5,
    }
}

async fn tracking_health(state: &AppState, sites: &[ScopeSite]) -> Result<Answer, ApiError> {
    let mut partial = vec![];
    let checked = checked_sites(sites, &mut partial);
    let mut items = vec![];
    for site in checked {
        let health = match collection_health(&state.pool, site.id).await {
            Ok(health) => health,
            Err(error) => {
                tracing::warn!(site = %site.id, ?error, "collection health failed");
                partial.push(self::partial(site, "unavailable"));
                continue;
            }
        };
        let cadence = health.cadence.clone().unwrap_or(Value::Null);
        let status = cadence["state"].as_str().unwrap_or("noData").to_owned();
        let remedies: Vec<Value> = cadence["remedies"]
            .as_array()
            .map(|remedies| remedies.iter().take(3).cloned().collect())
            .unwrap_or_default();
        items.push(json!({
            "siteId": site.id,
            "siteName": site.name,
            "state": status,
            "rank": health_rank(&status),
            "summary": cadence["summary"],
            "silentMinutes": cadence["silentMinutes"],
            "lastAcceptedAt": health.last_accepted_at,
            "acceptedTotal": health.accepted_total,
            "rejectedTotal": health.rejected_total,
            "lastRejectedAt": health.last_rejected_at,
            "lastRejectionCode": health.last_rejection_code,
            "trackerVersion": health.last_tracker_version,
            "remedies": remedies,
            "links": links(&state.public_url, site.id, "settings", None,
                format!("/api/sites/{}/collection-health", site.id)),
        }));
    }
    items.sort_by(|a, b| {
        a["rank"]
            .as_u64()
            .cmp(&b["rank"].as_u64())
            .then_with(|| {
                a["siteName"]
                    .as_str()
                    .map(str::to_lowercase)
                    .cmp(&b["siteName"].as_str().map(str::to_lowercase))
            })
            .then_with(|| a["siteId"].as_str().cmp(&b["siteId"].as_str()))
    });
    for item in &mut items {
        if let Some(object) = item.as_object_mut() {
            object.remove("rank");
        }
    }
    Ok(Answer {
        checked: checked.len(),
        items,
        partial,
        period: json!({"description": "Live collection health; not limited to the period."}),
        extra: None,
    })
}

/// Per site: human sessions referred by AI assistants vs the period before, the leading
/// assistants, conversions, and how traditional search compares.
async fn ai_visibility(
    state: &AppState,
    sites: &[ScopeSite],
    days: i64,
    now: DateTime<Utc>,
) -> Result<Answer, ApiError> {
    let mut partial = vec![];
    let checked = checked_sites(sites, &mut partial);
    let mut items = vec![];
    let mut limits = Value::Null;
    for site in checked {
        let Some(window) = site.window(days, now) else {
            partial.push(self::partial(site, "unavailable"));
            continue;
        };
        let report =
            match ai_visibility_routes::visibility_value(state, site.id, window.from, window.to)
                .await
            {
                Ok(report) => report,
                Err(error) => {
                    tracing::warn!(site = %site.id, ?error, "ai visibility failed");
                    partial.push(self::partial(site, "unavailable"));
                    continue;
                }
            };
        if !window.full_history {
            partial.push(self::partial(site, "shortHistory"));
        }
        let source = |kind: &str| {
            report["sources"]
                .as_array()
                .and_then(|sources| sources.iter().find(|source| source["kind"] == kind))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let ai = source("ai");
        let search = source("search");
        let mut platforms: Vec<Value> = report["platforms"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|platform| {
                platform["referrals"]["sessions"]
                    .as_i64()
                    .unwrap_or_default()
                    > 0
                    || platform["crawls"]["total"].as_i64().unwrap_or_default() > 0
            })
            .map(|platform| {
                json!({
                    "platform": platform["platform"],
                    "sessions": platform["referrals"]["sessions"],
                    "priorSessions": platform["referrals"]["priorSessions"],
                    "conversions": platform["referrals"]["conversions"],
                    "crawls": platform["crawls"]["total"],
                    "frequentCrawlsFewReferrals": platform["frequentCrawlsFewReferrals"],
                })
            })
            .collect();
        platforms.sort_by(|a, b| {
            b["sessions"]
                .as_i64()
                .cmp(&a["sessions"].as_i64())
                .then_with(|| b["crawls"].as_i64().cmp(&a["crawls"].as_i64()))
        });
        platforms.truncate(3);
        if limits.is_null() {
            limits = report["limits"].clone();
        }
        items.push(json!({
            "siteId": site.id,
            "siteName": site.name,
            "aiSessions": ai["sessions"],
            "priorAiSessions": if window.full_history { ai["priorSessions"].clone() } else { Value::Null },
            "aiGrowth": if window.full_history { ai["growth"].clone() } else { Value::Null },
            "aiConversions": ai["conversions"],
            "aiConversionRate": ai["conversionRate"],
            "searchSessions": search["sessions"],
            "searchConversionRate": search["conversionRate"],
            "topPlatforms": platforms,
            "directDeepLinkSessions": report["unknowns"]["directDeepLinkSessions"],
            "links": links(&state.public_url, site.id, "insights", Some((window.from, window.to)),
                format!("/api/sites/{}/ai-visibility?from={}&to={}", site.id, window.from, window.to)),
        }));
    }
    sort_by_number(&mut items, "aiSessions");
    Ok(Answer {
        checked: checked.len(),
        items,
        partial,
        period: rolling_period(days),
        extra: (!limits.is_null()).then_some(("limits", limits)),
    })
}

/// The weekly briefing the caller would be emailed, as structured data: one item per site, and
/// the headline action. Uses the caller's saved weekly timezone, or UTC.
async fn weekly_briefing(
    state: &AppState,
    user: Uuid,
    sites: &[ScopeSite],
    now: DateTime<Utc>,
) -> Result<Answer, ApiError> {
    use crate::briefings::{self as b, Cadence};
    let timezone: Option<String> = sqlx::query_scalar(
        "SELECT timezone FROM briefing_subscriptions
         WHERE user_id=$1 AND cadence='weekly' AND portfolio_id IS NULL",
    )
    .bind(user)
    .fetch_optional(&state.pool)
    .await?;
    let timezone = timezone.unwrap_or_else(|| "UTC".into());
    let in_scope: Vec<Uuid> = sites.iter().map(|site| site.id).collect();
    let briefing = briefing_routes::scoped_briefing(
        &state.pool,
        user,
        Cadence::Weekly,
        &timezone,
        now,
        None,
        Some(&in_scope),
    )
    .await?;
    let partial: Vec<Value> = sites
        .iter()
        .filter(|site| {
            !briefing
                .sites
                .iter()
                .any(|digest| digest.site_id == site.id)
        })
        .map(|site| self::partial(site, "notChecked"))
        .collect();
    let (from, to) = (briefing.from, briefing.to);
    let items: Vec<Value> = briefing
        .sites
        .iter()
        .map(|digest| {
            let previous = |value: i64| digest.comparison_available.then_some(value);
            json!({
                "siteId": digest.site_id,
                "siteName": digest.name,
                "visitors": digest.visitors,
                "previousVisitors": previous(digest.previous_visitors),
                "visitorChange": change(digest.visitors, previous(digest.previous_visitors)),
                "pageViews": digest.page_views,
                "previousPageViews": previous(digest.previous_page_views),
                "aiVisitors": digest.ai_visitors,
                "previousAiVisitors": previous(digest.previous_ai_visitors),
                "trackingIssue": digest.tracking_issue,
                "record": digest.record.as_ref().map(|record| json!({
                    "date": record.date, "pageViews": record.page_views,
                    "previousBest": record.previous_best,
                })),
                "seo": digest.seo.iter().take(3).map(|item| json!({
                    "subject": item.subject, "action": item.action,
                    "potentialClicks": item.potential_clicks,
                })).collect::<Vec<_>>(),
                "links": links(&state.public_url, digest.site_id, "overview", Some((from, to)),
                    format!("/api/sites/{}/overview?from={from}&to={to}", digest.site_id)),
            })
        })
        .collect();
    let top_action = if briefing.sites.is_empty() {
        Value::Null
    } else {
        json!(b::top_action(&briefing))
    };
    Ok(Answer {
        checked: items.len(),
        items,
        partial,
        period: json!({
            "from": from, "to": to, "timezone": briefing.timezone,
            "description": "The last seven days complete across the briefing and selected site timezones, compared with the week before.",
        }),
        extra: Some(("topAction", top_action)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_have_bounded_defaults() {
        assert_eq!(
            parse_params(&json!({})).unwrap(),
            Params {
                days: 7,
                limit: 10,
                sites: None
            }
        );
        assert_eq!(parse_params(&Value::Null).unwrap().limit, 10);
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let params = parse_params(&json!({"days": 28, "limit": 50,
            "siteIds": [b.to_string(), a.to_string(), b.to_string()]}))
        .unwrap();
        assert_eq!(params.days, 28);
        assert_eq!(params.limit, 50);
        let mut expected = vec![a, b];
        expected.sort();
        assert_eq!(params.sites, Some(expected));
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        for arguments in [
            json!({"days": 3}),
            json!({"days": "7"}),
            json!({"limit": 0}),
            json!({"limit": 51}),
            json!({"limit": 2.5}),
            json!({"siteIds": []}),
            json!({"siteIds": ["nope"]}),
            json!({"siteIds": "x"}),
            json!({"sort": "priority"}),
            json!([1]),
        ] {
            assert!(parse_params(&arguments).is_err(), "{arguments}");
        }
        let too_many: Vec<String> = (0..201).map(|_| Uuid::new_v4().to_string()).collect();
        assert!(parse_params(&json!({ "siteIds": too_many })).is_err());
    }

    #[test]
    fn query_strings_map_to_the_same_arguments() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let query: HashMap<String, String> = [
            ("days".to_owned(), "14".to_owned()),
            ("limit".to_owned(), "5".to_owned()),
            ("siteIds".to_owned(), format!("{a}, {b}")),
        ]
        .into();
        let arguments = query_arguments(&query).unwrap();
        assert_eq!(
            arguments,
            json!({"days": 14, "limit": 5, "siteIds": [a.to_string(), b.to_string()]})
        );
        assert!(parse_params(&arguments).is_ok());
        for (key, value) in [("days", "x"), ("limit", "1.5"), ("other", "1")] {
            let query: HashMap<String, String> = [(key.to_owned(), value.to_owned())].into();
            assert!(query_arguments(&query).is_err(), "{key}={value}");
        }
    }

    #[test]
    fn results_are_bounded_and_say_so() {
        let items: Vec<Value> = (0..12).map(|n| json!({"n": n})).collect();
        let (kept, total, truncated) = bounded(items.clone(), 10);
        assert_eq!((kept.len(), total, truncated), (10, 12, true));
        assert_eq!(kept[0]["n"], 0);
        let (kept, total, truncated) = bounded(items, 50);
        assert_eq!((kept.len(), total, truncated), (12, 12, false));
    }

    #[test]
    fn seo_scores_are_clicks_per_covered_day() {
        let rising = json!({"increasePerDay":50,"impressions":1000,"clicks":100});
        assert_eq!(daily_potential(&rising, 20), 5.0);
        assert_eq!(daily_potential(&json!({"potentialClicks":20}), 20), 1.0);
        let new_query = json!({"increasePerDay":null,"impressions":100,"clicks":40});
        assert_eq!(daily_potential(&new_query, 20), 2.0);
    }

    #[test]
    fn goal_changes_ignore_noise() {
        assert_eq!(goal_change(0, 10), Some("goalStopped"));
        assert_eq!(goal_change(5, 10), Some("goalDecline"));
        assert_eq!(goal_change(6, 10), Some("goalDecline"));
        assert_eq!(goal_change(7, 10), None);
        assert_eq!(goal_change(0, 4), None, "too few earlier completions");
        assert_eq!(goal_change(20, 10), None);
    }

    #[test]
    fn health_puts_outages_first() {
        let mut states = ["healthy", "quiet", "outage", "noData", "delayed"];
        states.sort_by_key(|state| health_rank(state));
        assert_eq!(states, ["outage", "delayed", "noData", "quiet", "healthy"]);
    }

    #[test]
    fn change_is_a_rounded_percentage_or_absent() {
        assert_eq!(change(40, Some(200)), Some(-80.0));
        assert_eq!(change(3, Some(0)), None);
        assert_eq!(change(3, None), None);
        assert_eq!(change(1, Some(3)), Some(-66.7));
    }

    #[test]
    fn attention_items_link_to_the_focused_panel() {
        let site = Uuid::new_v4();
        let item = attention_item(
            "https://a.example",
            7,
            json!({"siteId": site, "kind": "organicDecline",
                   "link": {"view": "pages", "from": "2026-03-04", "to": "2026-03-10",
                            "filter": {"dimension": "page", "value": "/guide"}}}),
        );
        assert_eq!(
            item["links"]["dashboard"],
            format!("https://a.example/app/{site}/pages?from=2026-03-04&to=2026-03-10&focus=page%3A%2Fguide")
        );
        assert_eq!(item["links"]["api"], "/api/portfolio/attention?days=7");
        assert_eq!(item["source"], "attention");
    }
}
