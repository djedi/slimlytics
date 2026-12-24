use serde_json::Value;
use uuid::Uuid;

pub const SITES_READ: &str = "sites:read";
pub const SITES_WRITE: &str = "sites:write";
pub const ANALYTICS_READ: &str = "analytics:read";
pub const ANALYTICS_WRITE: &str = "analytics:write";
pub const INTEGRATIONS_READ: &str = "integrations:read";
pub const INTEGRATIONS_WRITE: &str = "integrations:write";

const ALLOWED_SCOPES: [&str; 6] = [
    SITES_READ,
    SITES_WRITE,
    ANALYTICS_READ,
    ANALYTICS_WRITE,
    INTEGRATIONS_READ,
    INTEGRATIONS_WRITE,
];

pub fn required_scope(method: &str, path: &str) -> &'static str {
    if method == "DELETE" && path == "/api/account/tokens/current" {
        return SITES_READ;
    }
    if path.contains("/integrations/") {
        return if method == "GET" {
            INTEGRATIONS_READ
        } else {
            INTEGRATIONS_WRITE
        };
    }
    let analytics_path = [
        "/portfolio/attention",
        "/portfolio/intelligence/",
        "/sites/summary",
        "/overview",
        "/web-vitals",
        "/heatmaps",
        "/retention-cohorts",
        "/reports/",
        "/visitors",
        "/events",
        "/goals",
        "/conversions",
        "/funnels",
        "/annotations",
        "/report-subscriptions",
        "/alerts",
        "/account/notifications",
        "/seo-tasks",
        "/insights/",
        "/export.csv",
        "/stream",
    ]
    .iter()
    .any(|segment| path.contains(segment));
    if analytics_path {
        if method == "GET" {
            ANALYTICS_READ
        } else {
            ANALYTICS_WRITE
        }
    } else if method == "GET" {
        SITES_READ
    } else {
        SITES_WRITE
    }
}

pub fn validate_idempotency_key(value: &str) -> Result<&str, &'static str> {
    if (8..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
    {
        Ok(value)
    } else {
        Err("Idempotency-Key must be 8-128 URL-safe characters")
    }
}

/// The most sites one agent key may be limited to.
pub const MAX_TOKEN_SITES: usize = 200;

/// Which sites a new key may reach: an explicit list, or an explicit opt-in to every site.
/// Exactly one must be chosen; the list is deduplicated and sorted.
pub fn validate_site_selection(
    site_ids: Option<&[Uuid]>,
    all_sites: Option<bool>,
) -> Result<Option<Vec<Uuid>>, &'static str> {
    match (site_ids, all_sites) {
        (Some(_), Some(true)) => Err("choose either siteIds or allSites, not both"),
        (Some(ids), _) if ids.is_empty() || ids.len() > MAX_TOKEN_SITES => {
            Err("siteIds must list 1 to 200 site IDs")
        }
        (Some(ids), _) => {
            let mut ids = ids.to_vec();
            ids.sort();
            ids.dedup();
            Ok(Some(ids))
        }
        (None, Some(true)) => Ok(None),
        (None, _) => Err("choose the sites this key may access (siteIds), or set allSites to true"),
    }
}

/// What a REST path addresses, for site-limited keys.
#[derive(Debug, PartialEq, Eq)]
pub enum PathTarget {
    /// `/api/sites/{id}` or anything beneath it.
    Site(Uuid),
    /// A path that is not about one site.
    Other,
}

pub fn path_target(path: &str) -> PathTarget {
    path.strip_prefix("/api/sites/")
        .and_then(|rest| rest.split('/').next())
        .and_then(|segment| Uuid::parse_str(segment).ok())
        .map_or(PathTarget::Other, PathTarget::Site)
}

/// Paths a site-limited key may use besides its own sites' routes. Everything else that is not
/// about one site (portfolio views, cross-site summaries, account settings, site creation)
/// could reveal or change other sites, so it is refused.
pub fn site_limited_path_allowed(method: &str, path: &str) -> bool {
    matches!(
        (method, path),
        ("GET", "/api/sites") | ("GET", "/api/auth/me") | ("DELETE", "/api/account/tokens/current")
    )
}

/// The audited action for a REST call: method and path with IDs replaced, never the query.
pub fn audit_action(method: &str, path: &str) -> String {
    let path = path.split('?').next().unwrap_or_default();
    let normalized: Vec<&str> = path
        .split('/')
        .map(|segment| {
            if segment.starts_with('{') || Uuid::parse_str(segment).is_ok() {
                "{id}"
            } else {
                segment
            }
        })
        .collect();
    let mut action = format!("{method} {}", normalized.join("/"));
    action.truncate(200);
    action
}

/// The argument names of an audited call. Values are never shown back: they can contain
/// search queries, URLs or other text an agent was handed.
pub fn argument_keys(input: &Value) -> Vec<String> {
    let mut keys: Vec<String> = input
        .as_object()
        .map(|object| {
            object
                .keys()
                .take(50)
                .map(|key| key.chars().take(64).collect())
                .collect()
        })
        .unwrap_or_default();
    keys.sort();
    keys
}

pub fn validate_scopes(scopes: &[String]) -> Result<Vec<String>, &'static str> {
    if scopes.is_empty()
        || scopes.len() > ALLOWED_SCOPES.len()
        || scopes
            .iter()
            .any(|scope| !ALLOWED_SCOPES.contains(&scope.as_str()))
    {
        return Err("invalid API token scopes");
    }
    let mut result = scopes.to_vec();
    result.sort();
    result.dedup();
    Ok(result)
}
