use anyhow::{anyhow, bail, Context, Result};
use reqwest::{Method, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use url::Url;
use uuid::Uuid;

pub const DEFAULT_API_URL: &str = "https://slimlytics.com";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredAuth {
    pub api_url: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub id: Uuid,
    pub name: String,
    pub domain: String,
    pub timezone: String,
    pub allowed_origins: Vec<String>,
    pub retention_days: i32,
    pub write_key: Uuid,
    /// Secret server ingestion key. Only returned to site owners and admins whose token has
    /// `sites:write`; never printed by `site list`/`site show` (use `site keys`).
    #[serde(default, skip_serializing)]
    pub server_write_key: Option<Uuid>,
    /// Vouches for the visitor IP the beacon route forwards. Returned under the same rules as
    /// `server_write_key`, and absent on older servers. Never printed with the site.
    #[serde(default, skip_serializing)]
    pub proxy_key: Option<Uuid>,
    /// Last four characters of the server key (newer servers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_write_key_hint: Option<String>,
    /// Last four characters of the proxy key (newer servers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_key_hint: Option<String>,
    pub anti_adblock_server: String,
    pub anti_adblock_js_path: String,
    pub anti_adblock_beacon_path: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureSiteResponse {
    pub created: bool,
    pub site: Site,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteInput {
    pub name: String,
    pub domain: String,
    pub timezone: String,
    pub allowed_origins: Vec<String>,
    pub retention_days: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiAdblockInput {
    pub server_type: String,
    pub js_path: String,
    pub beacon_path: String,
}

/// A site's keys from `POST /api/sites/{id}/keys` (owners and admins with `sites:write`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteKeys {
    pub write_key: Uuid,
    pub server_write_key: Uuid,
    pub proxy_key: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Uuid,
    pub email: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenSummary {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub last_used_at: Option<String>,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenCreated {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    pub token: String,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackingSetup {
    pub site_id: Uuid,
    pub domain: String,
    pub server_type: String,
    pub javascript_path: String,
    pub beacon_path: String,
    pub server_config: String,
    pub snippet: String,
    pub script_test_url: String,
    pub beacon_test_url: String,
    pub server_ingest_url: String,
    /// Environment variable `server_config` reads the proxy key from.
    pub proxy_key_env: &'static str,
    /// How `server_config` references the proxy key, or the key itself with
    /// [`ProxyKey::Include`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_key_placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_key_hint: Option<String>,
    /// Only with [`ProxyKey::Include`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_key: Option<Uuid>,
    pub next_steps: Vec<String>,
}

/// Environment variable generated proxy configurations read the proxy key from.
pub const PROXY_KEY_ENV: &str = "SLIMLYTICS_PROXY_KEY";

/// Whether generated proxy configuration embeds the proxy key or references [`PROXY_KEY_ENV`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyKey {
    /// Reference `SLIMLYTICS_PROXY_KEY` in the server's own syntax (the default).
    Placeholder,
    /// Write the site's key into the configuration (`--include-proxy-key`).
    Include,
}

/// `SLIMLYTICS_PROXY_KEY` in each server's environment-variable syntax: Caddyfile reads
/// `{$VAR}` and Apache `${VAR}` when loading; render Nginx with `envsubst '${VAR}'`.
pub fn proxy_key_placeholder(server: &str) -> String {
    match server {
        "caddy" => format!("{{${PROXY_KEY_ENV}}}"),
        _ => format!("${{{PROXY_KEY_ENV}}}"),
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    token: String,
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    error: ErrorDetail,
}

#[derive(Debug, Deserialize)]
struct ErrorDetail {
    code: String,
    message: String,
}

#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl ApiClient {
    pub fn new(base_url: &str, token: Option<String>) -> Result<Self> {
        let base_url = normalize_api_url(base_url)?;
        Ok(Self {
            http: reqwest::Client::builder()
                .user_agent(concat!("slimlytics-cli/", env!("CARGO_PKG_VERSION")))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            base_url,
            token,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn request<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
        token: Option<&str>,
    ) -> Result<T> {
        let mut request = self
            .http
            .request(method, format!("{}{}", self.base_url, path));
        if let Some(value) = token.or(self.token.as_deref()) {
            request = request.bearer_auth(value);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .context("Slimlytics API request failed")?;
        let status = response.status();
        let bytes = response.bytes().await?;
        if !status.is_success() {
            if let Ok(error) = serde_json::from_slice::<ErrorEnvelope>(&bytes) {
                bail!("{}: {}", error.error.code, error.error.message);
            }
            bail!("Slimlytics API returned {status}");
        }
        serde_json::from_slice(&bytes).context("Slimlytics API returned invalid JSON")
    }

    async fn request_empty(&self, method: Method, path: &str) -> Result<()> {
        let mut request = self
            .http
            .request(method, format!("{}{}", self.base_url, path));
        if let Some(value) = self.token.as_deref() {
            request = request.bearer_auth(value);
        }
        let response = request
            .send()
            .await
            .context("Slimlytics API request failed")?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let bytes = response.bytes().await?;
        if let Ok(error) = serde_json::from_slice::<ErrorEnvelope>(&bytes) {
            bail!("{}: {}", error.error.code, error.error.message);
        }
        bail!("Slimlytics API returned {status}")
    }

    pub async fn login(&self, email: &str, password: &str) -> Result<String> {
        #[derive(Serialize)]
        struct Login<'a> {
            email: &'a str,
            password: &'a str,
        }
        Ok(self
            .request::<TokenResponse, _>(
                Method::POST,
                "/api/auth/login",
                Some(&Login { email, password }),
                None,
            )
            .await?
            .token)
    }

    /// Ends a password session once it has been exchanged for an API token.
    pub async fn logout(&self) -> Result<()> {
        self.request_empty(Method::POST, "/api/auth/logout").await
    }

    pub async fn create_api_token(
        &self,
        session_token: &str,
        name: &str,
        expires_in_days: i64,
    ) -> Result<ApiTokenCreated> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a> {
            name: &'a str,
            expires_in_days: i64,
            scopes: [&'a str; 6],
            // The CLI acts for the signed-in user across every site, so it opts in explicitly.
            all_sites: bool,
        }
        self.request(
            Method::POST,
            "/api/account/tokens",
            Some(&Input {
                name,
                expires_in_days,
                scopes: [
                    "sites:read",
                    "sites:write",
                    "analytics:read",
                    "analytics:write",
                    "integrations:read",
                    "integrations:write",
                ],
                all_sites: true,
            }),
            Some(session_token),
        )
        .await
    }

    pub async fn account(&self) -> Result<Account> {
        self.request::<Account, serde_json::Value>(Method::GET, "/api/auth/me", None, None)
            .await
    }

    pub async fn tokens(&self) -> Result<Vec<ApiTokenSummary>> {
        self.request::<Vec<ApiTokenSummary>, serde_json::Value>(
            Method::GET,
            "/api/account/tokens",
            None,
            None,
        )
        .await
    }

    pub async fn revoke_token(&self, id: Uuid) -> Result<()> {
        self.request_empty(Method::DELETE, &format!("/api/account/tokens/{id}"))
            .await
    }

    pub async fn revoke_current_token(&self) -> Result<()> {
        self.request_empty(Method::DELETE, "/api/account/tokens/current")
            .await
    }

    pub async fn site_keys(&self, id: Uuid) -> Result<SiteKeys> {
        self.request::<SiteKeys, serde_json::Value>(
            Method::POST,
            &format!("/api/sites/{id}/keys"),
            None,
            None,
        )
        .await
    }

    pub async fn sites(&self) -> Result<Vec<Site>> {
        self.request::<Vec<Site>, serde_json::Value>(Method::GET, "/api/sites", None, None)
            .await
    }

    pub async fn create_site(&self, input: &SiteInput) -> Result<Site> {
        self.request(Method::POST, "/api/sites", Some(input), None)
            .await
    }

    pub async fn ensure_site(&self, input: &SiteInput) -> Result<EnsureSiteResponse> {
        self.request(Method::POST, "/api/sites/ensure", Some(input), None)
            .await
    }

    pub async fn configure_tracking(&self, id: Uuid, input: &AntiAdblockInput) -> Result<Site> {
        self.request(
            Method::PUT,
            &format!("/api/sites/{id}/anti-adblock"),
            Some(input),
            None,
        )
        .await
    }

    pub async fn delete_site(&self, id: Uuid) -> Result<()> {
        self.request_empty(Method::DELETE, &format!("/api/sites/{id}"))
            .await
    }

    /// One portfolio intelligence tool (the same nine the MCP server offers).
    pub async fn portfolio_intelligence(
        &self,
        tool: &str,
        query: &PortfolioQuery,
    ) -> Result<serde_json::Value> {
        self.request::<serde_json::Value, serde_json::Value>(
            Method::GET,
            &portfolio_path(tool, query)?,
            None,
            None,
        )
        .await
    }
}

/// The portfolio intelligence tools, as API/MCP names.
pub const PORTFOLIO_TOOLS: [&str; 9] = [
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PortfolioQuery {
    pub days: Option<i64>,
    pub limit: Option<i64>,
    pub sites: Vec<Uuid>,
}

/// The request path for a tool, with the bounds the server enforces checked first.
pub fn portfolio_path(tool: &str, query: &PortfolioQuery) -> Result<String> {
    if !PORTFOLIO_TOOLS.contains(&tool) {
        bail!("unknown portfolio tool {tool}");
    }
    let mut params = vec![];
    if let Some(days) = query.days {
        if ![7, 14, 28].contains(&days) {
            bail!("--days must be 7, 14 or 28");
        }
        params.push(format!("days={days}"));
    }
    if let Some(limit) = query.limit {
        if !(1..=50).contains(&limit) {
            bail!("--limit must be from 1 to 50");
        }
        params.push(format!("limit={limit}"));
    }
    if query.sites.len() > 200 {
        bail!("at most 200 --site values are allowed");
    }
    if !query.sites.is_empty() {
        let ids: Vec<String> = query.sites.iter().map(Uuid::to_string).collect();
        params.push(format!("siteIds={}", ids.join(",")));
    }
    let mut path = format!("/api/portfolio/intelligence/{tool}");
    if !params.is_empty() {
        path.push('?');
        path.push_str(&params.join("&"));
    }
    Ok(path)
}

/// A short human summary of a portfolio intelligence response.
pub fn human_portfolio(value: &serde_json::Value) -> String {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let mut lines = vec![];
    let coverage = &value["coverage"];
    lines.push(format!(
        "{} — {} of {} sites checked",
        text(&value["tool"]),
        coverage["sitesChecked"],
        coverage["sitesInScope"]
    ));
    let alerts = &value["alerts"];
    if alerts["firing"].as_u64().unwrap_or_default() > 0 {
        lines.push(format!(
            "Alerts: {} firing, {} unread",
            alerts["firing"], alerts["unread"]
        ));
    }
    let items = value["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        lines.push("Nothing to report.".into());
    }
    for item in &items {
        let headline = ["title", "kind", "state"]
            .iter()
            .map(|key| text(&item[*key]))
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        let subject = text(&item["subject"]);
        let mut line = format!("- {}: {}", text(&item["siteName"]), headline);
        if !subject.is_empty() {
            line.push_str(&format!(" ({subject})"));
        }
        for key in ["visitors", "aiSessions"] {
            if let Some(number) = item[key].as_i64() {
                line.push_str(&format!(" {key}={number}"));
            }
        }
        lines.push(line);
        lines.push(format!("  {}", text(&item["links"]["dashboard"])));
    }
    if value["truncated"] == true {
        lines.push(format!(
            "Showing {} of {} items; raise --limit (up to 50) for more.",
            items.len(),
            value["totalItems"]
        ));
    }
    for entry in coverage["partial"].as_array().into_iter().flatten() {
        lines.push(format!(
            "Not fully checked: {} ({})",
            text(&entry["siteName"]),
            text(&entry["reason"])
        ));
    }
    lines.join("\n")
}

pub fn normalize_api_url(value: &str) -> Result<String> {
    let parsed = Url::parse(value.trim()).context("invalid Slimlytics API URL")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        bail!("Slimlytics API URL must use http or https");
    }
    if parsed.scheme() == "http" {
        let host = parsed.host_str().unwrap_or_default();
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback());
        if !loopback {
            bail!("plaintext HTTP is allowed only for loopback development");
        }
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("Slimlytics API URL cannot include a query or fragment");
    }
    if parsed.path() != "/" {
        bail!("Slimlytics API URL cannot include a path");
    }
    Ok(value.trim().trim_end_matches('/').to_owned())
}

pub fn normalize_domain(value: &str) -> Result<String> {
    let candidate = value.trim();
    let parsed = if candidate.contains("://") {
        Url::parse(candidate)?
    } else {
        Url::parse(&format!("https://{candidate}"))?
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        bail!("domain must use http or https");
    }
    if parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some() {
        bail!("domain cannot contain a path, query, or fragment");
    }
    if parsed.port().is_some() {
        bail!("domain cannot contain a port");
    }
    let host = parsed.host_str().ok_or_else(|| anyhow!("invalid domain"))?;
    if !host.contains('.') && host != "localhost" {
        bail!("invalid domain");
    }
    if host.chars().any(char::is_whitespace) {
        bail!("invalid domain");
    }
    Ok(host.to_ascii_lowercase())
}

pub fn find_site<'a>(sites: &'a [Site], selector: &str) -> Result<&'a Site> {
    let id = Uuid::parse_str(selector).ok();
    let matches = sites
        .iter()
        .filter(|site| Some(site.id) == id || site.domain.eq_ignore_ascii_case(selector))
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [site] => Ok(*site),
        [] => bail!("site not found: {selector}"),
        _ => bail!("site selector is ambiguous: {selector}; use a site ID"),
    }
}

pub fn default_auth_path() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os("SLIMLYTICS_CONFIG") {
        return Ok(PathBuf::from(value));
    }
    let directory =
        dirs::config_dir().ok_or_else(|| anyhow!("configuration directory unavailable"))?;
    Ok(directory.join("slimlytics").join("auth.json"))
}

pub fn save_auth(path: &Path, auth: &StoredAuth) -> Result<()> {
    if fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
    {
        bail!("refusing to write authentication through a symbolic link");
    }
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("invalid auth file path"))?;
    fs::create_dir_all(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        use std::time::{SystemTime, UNIX_EPOCH};
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("auth.json");
        let temporary = parent.join(format!(".{filename}.{}.{nonce}.tmp", std::process::id()));
        let result: Result<()> = (|| {
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true).mode(0o600);
            let mut file = options.open(&temporary)?;
            serde_json::to_writer_pretty(&mut file, auth)?;
            file.sync_all()?;
            fs::rename(&temporary, path)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
    }
    #[cfg(not(unix))]
    {
        fs::write(path, serde_json::to_vec_pretty(auth)?)?;
    }
    Ok(())
}

pub fn load_auth(path: &Path) -> Result<StoredAuth> {
    serde_json::from_slice(&fs::read(path).with_context(|| {
        format!(
            "not authenticated; run `slimlytics auth login` ({})",
            path.display()
        )
    })?)
    .context("invalid Slimlytics auth file")
}

/// Builds the first-party proxy configuration. With [`ProxyKey::Placeholder`] the collection
/// route reads the key from `SLIMLYTICS_PROXY_KEY`; [`ProxyKey::Include`] needs `site.proxy_key`.
pub fn tracking_setup(
    site: &Site,
    analytics_origin: &str,
    proxy_key: ProxyKey,
) -> Result<TrackingSetup> {
    if !valid_proxy_path(&site.anti_adblock_js_path, true)
        || !valid_proxy_path(&site.anti_adblock_beacon_path, false)
        || site.anti_adblock_js_path == site.anti_adblock_beacon_path
    {
        bail!("Slimlytics API returned unsafe first-party tracking paths");
    }
    let analytics = normalize_api_url(analytics_origin)?;
    let domain = normalize_domain(&site.domain)?;
    let website = format!("https://{domain}");
    let bootstrap_path = format!(
        "/p/{}/{}",
        site.write_key,
        site.anti_adblock_beacon_path.trim_start_matches('/')
    );
    // The beacon route forwards the visitor's IP, vouched for by the site's proxy key, so
    // locations and visitor IDs reflect the visitor rather than the website's server.
    // Servers without proxy keys return neither the key nor its hint; leave those configs as-is.
    let keyed = site.proxy_key.is_some() || site.proxy_key_hint.is_some();
    let key = match proxy_key {
        _ if !keyed => None,
        ProxyKey::Placeholder => Some(proxy_key_placeholder(&site.anti_adblock_server)),
        ProxyKey::Include => Some(
            site.proxy_key
                .ok_or_else(|| {
                    anyhow!(
                        "the proxy key is only available to site owners and admins with a sites:write token"
                    )
                })?
                .to_string(),
        ),
    };
    let (caddy_client_ip, nginx_client_ip, apache_client_ip) = match &key {
        Some(key) => (
            format!("\n\t\theader_up X-Slimlytics-Client-IP {{client_ip}}\n\t\theader_up X-Slimlytics-Proxy-Key {key}"),
            format!("\n    proxy_set_header X-Slimlytics-Client-IP $remote_addr;\n    proxy_set_header X-Slimlytics-Proxy-Key {key};"),
            format!(
                "\n<LocationMatch \"^{}$\">\n    RequestHeader set X-Slimlytics-Client-IP \"expr=%{{REMOTE_ADDR}}\"\n    RequestHeader set X-Slimlytics-Proxy-Key \"{key}\"\n</LocationMatch>",
                regex_escape(&site.anti_adblock_beacon_path)
            ),
        ),
        None => Default::default(),
    };
    let collect_path = format!("/api/collect/{}", site.write_key);
    let bootstrap = format!("{analytics}{bootstrap_path}");
    let collect = format!("{analytics}{collect_path}");
    let server_config = match site.anti_adblock_server.as_str() {
        "caddy" => format!(
            "# Slimlytics first-party tracking\nhandle {} {{\n\trewrite {} {}\n\treverse_proxy {} {{\n\t\theader_up Host {{upstream_hostport}}\n\t\theader_up -Cookie\n\t\theader_up -Authorization\n\t\theader_down -Set-Cookie\n\t}}\n}}\n\nhandle {} {{\n\trewrite {} {}\n\treverse_proxy {} {{\n\t\theader_up Host {{upstream_hostport}}\n\t\theader_up -Cookie\n\t\theader_up -Authorization{}\n\t\theader_down -Set-Cookie\n\t}}\n}}",
            site.anti_adblock_js_path,
            site.anti_adblock_js_path,
            bootstrap_path,
            analytics,
            site.anti_adblock_beacon_path,
            site.anti_adblock_beacon_path,
            collect_path,
            analytics,
            caddy_client_ip
        ),
        "nginx" => format!(
            "# Slimlytics first-party tracking\nlocation = {} {{\n    proxy_pass {};\n    proxy_set_header Host {};\n    proxy_set_header Cookie \"\";\n    proxy_set_header Authorization \"\";\n    proxy_set_header X-Forwarded-For $remote_addr;\n    proxy_hide_header Set-Cookie;\n    proxy_ssl_server_name on;\n    proxy_ssl_name {};\n}}\n\nlocation = {} {{\n    proxy_pass {};\n    proxy_set_header Host {};\n    proxy_set_header Cookie \"\";\n    proxy_set_header Authorization \"\";\n    proxy_set_header X-Forwarded-For $remote_addr;{}\n    proxy_hide_header Set-Cookie;\n    proxy_ssl_server_name on;\n    proxy_ssl_name {};\n}}",
            site.anti_adblock_js_path,
            bootstrap,
            Url::parse(&analytics)?.host_str().unwrap(),
            Url::parse(&analytics)?.host_str().unwrap(),
            site.anti_adblock_beacon_path,
            collect,
            Url::parse(&analytics)?.host_str().unwrap(),
            nginx_client_ip,
            Url::parse(&analytics)?.host_str().unwrap()
        ),
        "apache" => format!(
            "# Slimlytics first-party tracking\n# Requires mod_proxy, mod_proxy_http, mod_ssl, and mod_headers.\nSSLProxyEngine On\nProxyPassMatch \"^{}$\" \"{}\"\nProxyPassMatch \"^{}$\" \"{}\"\n<LocationMatch \"^(?:{}|{})$\">\n    RequestHeader unset Cookie\n    RequestHeader unset Authorization\n    RequestHeader unset X-Forwarded-For\n    Header always unset Set-Cookie\n</LocationMatch>{}",
            regex_escape(&site.anti_adblock_js_path),
            bootstrap,
            regex_escape(&site.anti_adblock_beacon_path),
            collect,
            regex_escape(&site.anti_adblock_js_path),
            regex_escape(&site.anti_adblock_beacon_path),
            apache_client_ip
        ),
        other => bail!("unsupported server type: {other}"),
    };
    Ok(TrackingSetup {
        site_id: site.id,
        domain: site.domain.clone(),
        server_type: site.anti_adblock_server.clone(),
        javascript_path: site.anti_adblock_js_path.clone(),
        beacon_path: site.anti_adblock_beacon_path.clone(),
        server_config,
        snippet: format!(
            r#"<script async src="{}"></script>"#,
            site.anti_adblock_js_path
        ),
        script_test_url: format!("{website}{}", site.anti_adblock_js_path),
        beacon_test_url: format!("{website}{}", site.anti_adblock_beacon_path),
        server_ingest_url: format!("{analytics}/api/ingest"),
        proxy_key_env: PROXY_KEY_ENV,
        proxy_key_placeholder: key.clone(),
        proxy_key_hint: site
            .proxy_key_hint
            .clone()
            .or_else(|| site.proxy_key.map(|key| key_hint(&key.to_string()))),
        proxy_key: if proxy_key == ProxyKey::Include {
            site.proxy_key
        } else {
            None
        },
        next_steps: {
            let mut steps = Vec::new();
            if keyed && proxy_key == ProxyKey::Placeholder {
                let placeholder = proxy_key_placeholder(&site.anti_adblock_server);
                steps.push(format!(
                    "Set {PROXY_KEY_ENV} in the web server's private environment to the site's proxy key (`slimlytics site keys {}` or the dashboard's Anti-adblock tracking settings). Keep it out of the repository.",
                    site.domain
                ));
                steps.push(match site.anti_adblock_server.as_str() {
                    "nginx" => format!("Nginx does not read environment variables: render serverConfig with envsubst '{placeholder}' (or the official image's /etc/nginx/templates) before loading it."),
                    "caddy" => format!("Caddy reads {placeholder} from the environment when the Caddyfile loads."),
                    _ => format!("Apache substitutes {placeholder} from the environment at startup."),
                });
            }
            steps.push("Install serverConfig in the website's Caddy, Nginx, or Apache configuration and reload the server.".into());
            steps.push("Add snippet to every page before the closing </body> tag.".into());
            steps.push("Open scriptTestUrl and beaconTestUrl; both must return HTTP 200.".into());
            steps
        },
    })
}

fn key_hint(key: &str) -> String {
    format!("…{}", &key[key.len().saturating_sub(4)..])
}

fn regex_escape(value: &str) -> String {
    let mut escaped = String::new();
    for character in value.chars() {
        if matches!(
            character,
            '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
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

pub fn ensure_success_status(status: StatusCode) -> Result<()> {
    if status.is_success() {
        Ok(())
    } else {
        bail!("HTTP {status}")
    }
}
