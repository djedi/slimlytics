#[path = "account_security.rs"]
mod account_security;
#[path = "admin_routes.rs"]
mod admin_routes;
#[path = "app/ai_visibility.rs"]
mod ai_visibility_routes;
#[path = "app/alert_destinations.rs"]
mod alert_destination_routes;
#[path = "app/alerts.rs"]
mod alert_routes;
#[path = "app/branding.rs"]
mod branding_routes;
#[path = "app/briefings.rs"]
mod briefing_routes;
#[path = "app/heatmaps.rs"]
mod heatmap_routes;
#[path = "app/provider_revenue.rs"]
mod provider_revenue_routes;
#[path = "app/retention_cohorts.rs"]
mod retention_cohort_routes;
#[path = "app/revenue_attribution.rs"]
mod revenue_attribution_routes;
#[path = "app/web_vitals.rs"]
mod web_vitals_routes;
pub use briefing_routes::{deliver_briefings, enqueue_briefings};
#[path = "billing_routes.rs"]
mod billing_routes;
#[path = "app/intelligence.rs"]
mod intelligence;
#[path = "mcp_oauth.rs"]
mod mcp_oauth;
#[path = "app/portfolio.rs"]
mod portfolio_routes;
#[path = "app/seo_tasks.rs"]
mod seo_task_routes;
#[path = "app/shares.rs"]
mod share_routes;
#[path = "tracking_setup.rs"]
mod tracking_setup;
use crate::{
    agent::{
        argument_keys, audit_action, path_target, required_scope, site_limited_path_allowed,
        validate_idempotency_key, validate_scopes, validate_site_selection, PathTarget,
        ANALYTICS_READ, ANALYTICS_WRITE, SITES_READ, SITES_WRITE,
    },
    auth::{
        generate_api_token, generate_refresh_token, hash_api_token, hash_password_async,
        issue_session_token, verify_password_async, verify_token,
    },
    bing_webmaster::{
        api_url, authorization_url as bing_authorization_url, bing_error_message,
        matching_site_url, merge_metrics, method_url, parse_date, pkce_challenge, position,
        report_value, same_site_url, site_url_for, token_url as bing_token_url,
        verification_methods, BingConfig, BingOAuthConfig, Credential as BingCredential,
        Metric as BingMetric,
    },
    briefs::{build_marketing_brief, deliver_report},
    enrichment::{location_from_headers, AsnDb, GeoIp},
    error::ApiError,
    goals::{validate_goal, GoalDefinition},
    identity::derive_ids,
    marketing::marketing_context,
    models::*,
    path_rules::{normalize_pattern as normalize_path_pattern, path_excluded, MAX_EXCLUDED_PATHS},
    porkbun::{is_dns_label, key_hint, relative_name, zone_candidates, PorkbunConfig},
    privacy::sanitize_url,
    report_query::{
        bind_all, conditions as filter_conditions, describe as describe_filters,
        find as find_dimension, is_session as is_session_dimension, names as dimension_names,
        parse_filters, sql_timezone, Bind as FilterBind, Dimension as ReportDimension,
        Filter as ReportFilter, CHANNEL_SQL_AT_4, CHANNEL_SQL_AT_6, DAILY_CONVERSIONS_SQL,
        EVENT_DIMENSIONS, MAX_FILTERS, MAX_TIME_ROWS, MAX_VALUES as MAX_FILTER_VALUES,
        MAX_VALUE_LENGTH as MAX_FILTER_VALUE_LENGTH, OPS as FILTER_OPS, ORGANIC_LANDINGS_SQL,
        REFERRER_SQL, SEARCH_CONSOLE_DIMENSIONS, SEARCH_PAGE_DAILY_CLICKS_SQL,
        SEARCH_QUERY_PAGES_SQL, SOURCE_SQL,
    },
    reporting::{
        compare_bounds, compare_shift, date_bounds, hour_slots, DateBounds, HourSlot, TrafficView,
    },
    search_console::{
        authorization_url, decrypt_token, domain_property, encrypt_token, forbidden_message,
        integration_status, missing_scopes, oauth_state, preferred_property, previous_period,
        refresh_date_range, search_landings, seo_opportunities, site_resource_url, state_hash,
        verification_request, verified_property_urls, IntegrationStatus, LandingInputs,
        LandingThresholds, OrganicLanding, QueryPage, SearchConsoleConfig, SeoKind, SeoMetric,
        SeoSource, SeoThresholds,
    },
    server_ingest::{
        server_event_classification, valid_server_event_name, validate_server_event,
        ServerEventBatch,
    },
    site_icon::{fetch_favicon, normalize_color},
    traffic::{
        browser_bot_reason, classify_traffic, client_metadata, collection_origin_allowed,
        hosting_network, origin_allowed, RateLimiter,
    },
    webhooks::{signing_secret, validate_webhook_url},
};
use axum::{
    body::Body,
    extract::{ConnectInfo, FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, StatusCode},
    response::{sse::Event, IntoResponse, Redirect, Response, Sse},
    routing::{delete, get, post, put},
    Json, Router,
};
use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::{BTreeSet, HashMap},
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::{
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};
use url::Url;
use uuid::Uuid;

type CsvRow = (
    DateTime<Utc>,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);

#[derive(Clone, Debug, Serialize)]
pub struct StreamMessage {
    pub id: i64,
    pub site_id: Uuid,
    pub payload: Value,
}

const SITE_COLLECT_CACHE_TTL: Duration = Duration::from_secs(30);
const SITE_COLLECT_CACHE_MAX: usize = 4096;

#[derive(Clone)]
struct SiteCollectMeta {
    id: Uuid,
    allowed_origins: Vec<String>,
    proxy_key: Uuid,
    excluded_paths: Vec<String>,
}

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    public_url: Arc<String>,
    jwt_secret: Arc<String>,
    identity_secret: Arc<Vec<u8>>,
    limiter: RateLimiter,
    login_limiter: RateLimiter,
    /// Dynamic client registration, keyed by client IP so one source cannot block everyone.
    oauth_register_limiter: RateLimiter,
    /// Unauthenticated passkey sign-in challenges, keyed by client IP.
    passkey_limiter: RateLimiter,
    /// Installation checks fetch the customer's website, so they are limited per site.
    install_check_limiter: RateLimiter,
    /// Public tracker detector: per client (hashed IP), per destination host, and overall, so
    /// it can neither be abused to hammer one site nor become a general outbound fetcher.
    detector_client_limiter: RateLimiter,
    detector_host_limiter: RateLimiter,
    detector_global_limiter: RateLimiter,
    /// Per-site SSE broadcast channels so events on one site never wake subscribers of another.
    stream_channels: Arc<DashMap<Uuid, broadcast::Sender<StreamMessage>>>,
    /// Short-TTL cache of site collection metadata keyed by write_key.
    site_collect_cache: Arc<DashMap<Uuid, (Instant, SiteCollectMeta)>>,
    internal_ips: Arc<Vec<IpAddr>>,
    access_token_ttl_seconds: i64,
    trust_proxy: bool,
    geoip: Option<Arc<GeoIp>>,
    /// Recognises hosting networks, whose browser traffic is classed as likely automated.
    asn: Option<Arc<AsnDb>>,
    search_console: Option<Arc<SearchConsoleConfig>>,
    bing: Option<Arc<BingConfig>>,
    porkbun: Option<Arc<PorkbunConfig>>,
    /// Hosted-plan billing; `None` (the default) means no plans or limits.
    billing: Option<Arc<crate::billing::BillingConfig>>,
    http: reqwest::Client,
    /// Previous-period distinct visitors per (site, period start, period end). Those periods
    /// have ended, so the all-sites dashboard reuses them instead of rescanning raw events.
    previous_visitors: Arc<DashMap<PreviousPeriodKey, (Instant, i64)>>,
    /// Share-link payloads keyed by (link id, link updated_at in microseconds), never by site,
    /// so two links on one site never see each other's metrics and an edit is never stale.
    share_cache: Arc<share_routes::ShareCache>,
    /// Full git commit id of the running release, reported by `/health` for deployment smoke checks.
    revision: Option<Arc<String>>,
    /// Email briefings (#145): whether an SMTP mailer and an optional AI summarizer are configured.
    briefing_email: Option<crate::briefings::SmtpConfig>,
    briefing_ai: bool,
}
impl AppState {
    pub fn new(pool: PgPool, jwt_secret: String, identity_secret: Vec<u8>) -> Self {
        Self {
            pool,
            public_url: Arc::new("http://localhost:8080".into()),
            jwt_secret: Arc::new(jwt_secret),
            identity_secret: Arc::new(identity_secret),
            limiter: RateLimiter::new(120, Duration::from_secs(60)),
            login_limiter: RateLimiter::new(10, Duration::from_secs(60)),
            oauth_register_limiter: RateLimiter::new(20, Duration::from_secs(3600)),
            passkey_limiter: RateLimiter::new(30, Duration::from_secs(60)),
            install_check_limiter: RateLimiter::new(6, Duration::from_secs(60)),
            detector_client_limiter: RateLimiter::new(5, Duration::from_secs(60)),
            detector_host_limiter: RateLimiter::new(10, Duration::from_secs(60)),
            detector_global_limiter: RateLimiter::new(120, Duration::from_secs(60)),
            stream_channels: Arc::new(DashMap::new()),
            site_collect_cache: Arc::new(DashMap::new()),
            internal_ips: Arc::new(Vec::new()),
            access_token_ttl_seconds: 3600,
            trust_proxy: false,
            geoip: None,
            asn: None,
            search_console: None,
            bing: None,
            porkbun: None,
            billing: None,
            http: reqwest::Client::new(),
            previous_visitors: Arc::new(DashMap::new()),
            share_cache: Arc::default(),
            revision: None,
            briefing_email: None,
            briefing_ai: false,
        }
    }
    /// Records which briefing features this server can deliver; the API reports them so the UI
    /// never offers an option that cannot work.
    pub fn with_briefing_features(
        mut self,
        email: Option<crate::briefings::SmtpConfig>,
        ai: bool,
    ) -> Self {
        self.briefing_email = email;
        self.briefing_ai = ai;
        self
    }
    fn subscribe_site(&self, site: Uuid) -> broadcast::Receiver<StreamMessage> {
        self.stream_channels
            .entry(site)
            .or_insert_with(|| broadcast::channel(256).0)
            .subscribe()
    }
    fn publish_stream(&self, message: StreamMessage) {
        let site = message.site_id;
        let remove = if let Some(tx) = self.stream_channels.get(&site) {
            if tx.receiver_count() == 0 {
                true
            } else {
                let _ = tx.send(message);
                false
            }
        } else {
            false
        };
        if remove {
            self.stream_channels
                .remove_if(&site, |_, tx| tx.receiver_count() == 0);
        }
    }
    async fn lookup_collect_site(&self, key: Uuid) -> Result<Option<SiteCollectMeta>, ApiError> {
        let now = Instant::now();
        if let Some(entry) = self.site_collect_cache.get(&key) {
            if now.duration_since(entry.0) < SITE_COLLECT_CACHE_TTL {
                return Ok(Some(entry.1.clone()));
            }
        }
        let row: Option<(Uuid, Vec<String>, Uuid, Vec<String>)> = sqlx::query_as(
            "SELECT id,allowed_origins,proxy_key,excluded_paths FROM sites WHERE write_key=$1",
        )
        .bind(key)
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, allowed_origins, proxy_key, excluded_paths)) = row else {
            self.site_collect_cache.remove(&key);
            return Ok(None);
        };
        let meta = SiteCollectMeta {
            id,
            allowed_origins,
            proxy_key,
            excluded_paths,
        };
        if self.site_collect_cache.len() > SITE_COLLECT_CACHE_MAX {
            self.site_collect_cache.retain(|_, (cached_at, _)| {
                now.duration_since(*cached_at) < SITE_COLLECT_CACHE_TTL
            });
        }
        self.site_collect_cache.insert(key, (now, meta.clone()));
        Ok(Some(meta))
    }
    fn invalidate_site_collect_cache(&self, site: Uuid) {
        self.site_collect_cache
            .retain(|_, (_, meta)| meta.id != site);
    }
    pub fn with_public_url(mut self, value: &str) -> Result<Self, ApiError> {
        let url =
            Url::parse(value).map_err(|_| ApiError::BadRequest("invalid public URL".into()))?;
        if url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !(url.scheme() == "https"
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
        {
            return Err(ApiError::BadRequest(
                "public URL must be an HTTPS origin (HTTP loopback allowed)".into(),
            ));
        }
        self.public_url = Arc::new(url.as_str().trim_end_matches('/').into());
        Ok(self)
    }
    /// Accepts only a full lowercase git commit id (SHA-1 or SHA-256), so `/health` never
    /// reports a branch name or an abbreviated, ambiguous id.
    pub fn with_revision(mut self, value: Option<&str>) -> Result<Self, ApiError> {
        self.revision = match value {
            None => None,
            Some(v)
                if matches!(v.len(), 40 | 64)
                    && v.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                Some(Arc::new(v.to_owned()))
            }
            Some(_) => {
                return Err(ApiError::BadRequest(
                    "revision must be a full lowercase git commit id".into(),
                ))
            }
        };
        Ok(self)
    }
    pub fn with_internal_ips(mut self, ips: Vec<IpAddr>) -> Self {
        self.internal_ips = Arc::new(ips);
        self
    }
    pub fn with_access_token_ttl(mut self, seconds: i64) -> Self {
        self.access_token_ttl_seconds = seconds;
        self
    }
    pub fn with_trust_proxy(mut self, trust_proxy: bool) -> Self {
        self.trust_proxy = trust_proxy;
        self
    }
    pub fn with_asn(mut self, asn: AsnDb) -> Self {
        self.asn = Some(Arc::new(asn));
        self
    }
    pub fn with_geoip(mut self, geoip: GeoIp) -> Self {
        self.geoip = Some(Arc::new(geoip));
        self
    }
    pub fn with_search_console(mut self, config: SearchConsoleConfig) -> Self {
        self.search_console = Some(Arc::new(config));
        self
    }
    pub fn with_porkbun(mut self, config: PorkbunConfig) -> Self {
        self.porkbun = Some(Arc::new(config));
        self
    }
    pub fn with_bing(mut self, config: BingConfig) -> Self {
        self.bing = Some(Arc::new(config));
        self
    }
    pub fn with_billing(mut self, config: crate::billing::BillingConfig) -> Self {
        self.billing = Some(Arc::new(config));
        self
    }
}

#[derive(Clone, Copy)]
struct CurrentUser(Uuid);
impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            Caller::from_request_parts(parts, state).await?.user_id,
        ))
    }
}

type TokenAccessRow = (Uuid, Uuid, Vec<String>, Option<Vec<Uuid>>, bool);

/// The signed-in user plus, for API tokens, the token's scopes (`None` for a dashboard session).
#[derive(Clone)]
struct Caller {
    user_id: Uuid,
    token_scopes: Option<Vec<String>>,
    /// For a site-limited API key, the only sites it may reach (`None`: every site).
    site_ids: Option<Vec<Uuid>>,
}

impl Caller {
    /// Whether this credential may receive a site's secret keys: dashboard sessions may, API
    /// tokens need `sites:write`. Membership role is checked separately.
    fn may_receive_site_keys(&self) -> bool {
        self.token_scopes
            .as_ref()
            .is_none_or(|scopes| scopes.iter().any(|scope| scope == SITES_WRITE))
    }
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let value = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        if value.starts_with("slyt_") {
            let token: Option<TokenAccessRow> =
                sqlx::query_as(
                    "SELECT id,user_id,scopes,site_ids,
                   (last_used_at IS NULL OR last_used_at < now() - interval '5 minutes')
                 FROM api_tokens
                 WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>now() AND oauth_resource IS NULL",
                )
                .bind(hash_api_token(value))
                .fetch_optional(&state.pool)
                .await?;
            let (token_id, user, scopes, site_ids, touch) = token.ok_or(ApiError::Unauthorized)?;
            if touch {
                let _ = sqlx::query("UPDATE api_tokens SET last_used_at=now() WHERE id=$1")
                    .bind(token_id)
                    .execute(&state.pool)
                    .await;
            }
            let (method, path) = (parts.method.as_str(), parts.uri.path());
            let target = path_target(path);
            let required = required_scope(method, path);
            // Scope first, then the key's site list: another site answers like a missing one.
            let verdict = if !scopes.iter().any(|scope| scope == required) {
                Err(ApiError::Forbidden)
            } else {
                match (&site_ids, &target) {
                    (None, _) => Ok(()),
                    (Some(ids), PathTarget::Site(site)) if ids.contains(site) => Ok(()),
                    (Some(_), PathTarget::Site(_)) => Err(ApiError::NotFound),
                    (Some(_), PathTarget::Other) if site_limited_path_allowed(method, path) => {
                        Ok(())
                    }
                    (Some(_), PathTarget::Other) => Err(ApiError::Forbidden),
                }
            };
            let site = match target {
                PathTarget::Site(site) => Some(site),
                PathTarget::Other => None,
            };
            write_agent_audit(
                &state.pool,
                AgentAudit {
                    user_id: user,
                    api_token_id: Some(token_id),
                    site,
                    action: &audit_action(
                        method,
                        parts
                            .extensions
                            .get::<axum::extract::MatchedPath>()
                            .map_or("/unknown", |route| route.as_str()),
                    ),
                    request_id: request_id(&parts.headers),
                    input: &json!({}),
                    outcome: if verdict.is_ok() { "allowed" } else { "denied" },
                },
            )
            .await;
            verdict?;
            return Ok(Self {
                user_id: user,
                token_scopes: Some(scopes),
                site_ids,
            });
        }
        Ok(Self {
            user_id: authenticate_jwt(state, value).await?.user_id,
            token_scopes: None,
            site_ids: None,
        })
    }
}

/// A verified browser/CLI sign-in (never an API token).
#[derive(Clone, Copy)]
struct SignedIn {
    user_id: Uuid,
    /// `None` only for access tokens issued before sessions existed.
    session_id: Option<Uuid>,
}

fn bearer(headers: &HeaderMap) -> Result<&str, ApiError> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError::Unauthorized)
}

/// Verifies a session JWT and that its session is live and its account enabled, so signing
/// out, revoking a device, or disabling an account takes effect immediately. Tokens without a
/// session (issued before sessions existed) are refused: nothing could revoke them early.
async fn authenticate_jwt(state: &AppState, value: &str) -> Result<SignedIn, ApiError> {
    let claims = verify_token(value, &state.jwt_secret).map_err(|_| ApiError::Unauthorized)?;
    let session = claims.sid.ok_or(ApiError::Unauthorized)?;
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_sessions s JOIN users u ON u.id=s.user_id
         WHERE s.id=$1 AND s.user_id=$2 AND s.revoked_at IS NULL AND s.expires_at>now()
           AND u.disabled_at IS NULL)",
    )
    .bind(session)
    .bind(claims.sub)
    .fetch_one(&state.pool)
    .await?;
    if !active {
        return Err(ApiError::Unauthorized);
    }
    Ok(SignedIn {
        user_id: claims.sub,
        session_id: Some(session),
    })
}

impl FromRequestParts<AppState> for SignedIn {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let value = bearer(&parts.headers)?;
        if value.starts_with("slyt_") {
            return Err(ApiError::Forbidden);
        }
        authenticate_jwt(state, value).await
    }
}

#[derive(Clone, Copy)]
struct SessionUser(Uuid);
impl FromRequestParts<AppState> for SessionUser {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            authenticate_jwt(state, bearer(&parts.headers)?)
                .await?
                .user_id,
        ))
    }
}

#[derive(Clone)]
struct AgentUser {
    user_id: Uuid,
    api_token_id: Option<Uuid>,
    scopes: Vec<String>,
    /// For a site-limited API key, the only sites it may reach (`None`: every site).
    site_ids: Option<Vec<Uuid>>,
}

impl AgentUser {
    fn permits_site(&self, site: Uuid) -> bool {
        self.site_ids.as_ref().is_none_or(|ids| ids.contains(&site))
    }

    fn require(&self, scope: &str) -> Result<(), ApiError> {
        self.scopes
            .iter()
            .any(|value| value == scope)
            .then_some(())
            .ok_or(ApiError::Forbidden)
    }
}

impl FromRequestParts<AppState> for AgentUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let value = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        if value.starts_with("slyt_") {
            let row: Option<TokenAccessRow> = sqlx::query_as(
                "SELECT id,user_id,scopes,site_ids,
                   (last_used_at IS NULL OR last_used_at < now() - interval '5 minutes')
                 FROM api_tokens
                 WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>now() AND (oauth_resource IS NULL OR oauth_resource=$2)
                   AND (access_expires_at IS NULL OR access_expires_at>now())",
            )
            .bind(hash_api_token(value))
            .bind(format!("{}/api/mcp", state.public_url))
            .fetch_optional(&state.pool)
            .await?;
            let (api_token_id, user_id, scopes, site_ids, touch) =
                row.ok_or(ApiError::Unauthorized)?;
            if touch {
                let _ = sqlx::query("UPDATE api_tokens SET last_used_at=now() WHERE id=$1")
                    .bind(api_token_id)
                    .execute(&state.pool)
                    .await;
            }
            return Ok(Self {
                user_id,
                api_token_id: Some(api_token_id),
                scopes,
                site_ids,
            });
        }
        let user_id = authenticate_jwt(state, value).await?.user_id;
        Ok(Self {
            user_id,
            api_token_id: None,
            site_ids: None,
            scopes: vec![
                SITES_READ.into(),
                "sites:write".into(),
                ANALYTICS_READ.into(),
                "analytics:write".into(),
                "integrations:read".into(),
                "integrations:write".into(),
            ],
        })
    }
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .merge(mcp_oauth::routes())
        .merge(billing_routes::routes())
        .merge(account_security::routes())
        .merge(admin_routes::routes())
        .merge(portfolio_routes::routes())
        .merge(intelligence::routes())
        .merge(ai_visibility_routes::routes())
        .merge(revenue_attribution_routes::routes())
        .merge(provider_revenue_routes::routes())
        .merge(web_vitals_routes::routes())
        .merge(heatmap_routes::routes())
        .merge(retention_cohort_routes::routes())
        .merge(seo_task_routes::routes())
        .merge(alert_routes::routes())
        .merge(alert_destination_routes::routes())
        .merge(briefing_routes::routes())
        .merge(branding_routes::routes())
        .merge(share_routes::routes())
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/openapi.json", get(openapi_document))
        .route("/api/docs", get(scalar_docs))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/me", get(me))
        .route("/api/auth/refresh", post(refresh_session))
        .route("/api/auth/logout", post(logout))
        .route(
            "/api/account/tokens",
            get(list_api_tokens).post(create_api_token),
        )
        .route(
            "/api/account/tokens/current",
            delete(revoke_current_api_token),
        )
        .route("/api/account/tokens/{token_id}", delete(revoke_api_token))
        .route(
            "/api/account/tokens/{token_id}/activity",
            get(api_token_activity),
        )
        .route(
            "/api/account/integrations/porkbun",
            get(porkbun_status).put(save_porkbun).delete(delete_porkbun),
        )
        .route("/api/sites", get(list_sites).post(create_site))
        .route("/api/sites/ensure", post(ensure_site_route))
        .route(
            "/api/sites/{site_id}",
            get(get_site).put(update_site).delete(delete_site),
        )
        .route(
            "/api/sites/{site_id}/icon",
            get(get_site_icon).put(update_site_icon),
        )
        .route(
            "/api/sites/{site_id}/internal-domains",
            put(update_internal_domains),
        )
        .route(
            "/api/sites/{site_id}/excluded-paths",
            put(update_excluded_paths),
        )
        .route("/api/sites/{site_id}/keys", post(site_keys))
        .route("/api/sites/{site_id}/rotate-key", post(rotate_key))
        .route(
            "/api/sites/{site_id}/rotate-server-key",
            post(rotate_server_key),
        )
        .route(
            "/api/sites/{site_id}/rotate-proxy-key",
            post(rotate_proxy_key),
        )
        .route(
            "/api/sites/{site_id}/anti-adblock",
            axum::routing::put(update_anti_adblock),
        )
        .route(
            "/api/sites/{site_id}/collection-health",
            get(get_collection_health),
        )
        .route(
            "/api/sites/{site_id}/installation-check",
            post(installation_check),
        )
        .route("/api/tools/tracker-check", post(public_tracker_check))
        .route("/api/sites/summary", get(site_summaries))
        .route("/api/sites/{site_id}/overview", get(overview))
        .route("/api/sites/{site_id}/reports/{dimension}", get(report))
        .route(
            "/api/sites/{site_id}/excluded-traffic",
            get(excluded_traffic),
        )
        .route(
            "/api/sites/{site_id}/insights/journeys",
            get(common_journeys),
        )
        .route(
            "/api/sites/{site_id}/insights/attribution",
            get(attribution),
        )
        .route("/api/sites/{site_id}/insights/anomalies", get(anomalies))
        .route(
            "/api/sites/{site_id}/annotations",
            get(list_annotations).post(create_annotation),
        )
        .route(
            "/api/sites/{site_id}/annotations/{annotation_id}",
            delete(delete_annotation),
        )
        .route(
            "/api/sites/{site_id}/funnels",
            get(list_funnels).post(create_funnel),
        )
        .route(
            "/api/sites/{site_id}/funnels/{funnel_id}",
            delete(delete_funnel),
        )
        .route(
            "/api/sites/{site_id}/funnels/{funnel_id}/report",
            get(funnel_report),
        )
        .route(
            "/api/sites/{site_id}/report-subscriptions",
            get(list_report_subscriptions).post(create_report_subscription),
        )
        .route(
            "/api/sites/{site_id}/report-subscriptions/{subscription_id}",
            axum::routing::put(update_report_subscription).delete(delete_report_subscription),
        )
        .route(
            "/api/sites/{site_id}/report-subscriptions/{subscription_id}/deliver",
            post(deliver_report_subscription),
        )
        .route(
            "/api/sites/{site_id}/report-subscriptions/{subscription_id}/deliveries",
            get(list_report_deliveries),
        )
        .route(
            "/api/sites/{site_id}/integrations/search-console",
            get(search_console_status).delete(disconnect_search_console),
        )
        .route(
            "/api/sites/{site_id}/integrations/search-console/connect",
            post(connect_search_console),
        )
        .route(
            "/api/sites/{site_id}/integrations/search-console/sync",
            post(sync_search_console),
        )
        .route(
            "/api/sites/{site_id}/integrations/search-console/property",
            post(add_search_console_property),
        )
        .route(
            "/api/sites/{site_id}/integrations/search-console/property/verify",
            post(verify_search_console_property),
        )
        .route(
            "/api/sites/{site_id}/reports/search-console",
            get(search_console_report),
        )
        .route(
            "/api/sites/{site_id}/reports/seo-opportunities",
            get(seo_opportunities_report),
        )
        .route(
            "/api/sites/{site_id}/reports/search-landings",
            get(search_landings_report),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing",
            get(bing_status).post(connect_bing).delete(disconnect_bing),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing/sync",
            post(sync_bing),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing/oauth",
            post(start_bing_oauth),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing/oauth/complete",
            post(complete_bing_oauth),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing/site",
            post(add_bing_site),
        )
        .route(
            "/api/sites/{site_id}/integrations/bing/site/verify",
            post(verify_bing_site),
        )
        .route("/api/sites/{site_id}/reports/bing", get(bing_report))
        .route(
            "/api/integrations/search-console/callback",
            get(search_console_callback),
        )
        .route(
            "/api/mcp",
            post(mcp)
                .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
                .layer(axum::middleware::map_response_with_state(
                    state.clone(),
                    mcp_challenge,
                )),
        )
        .route("/api/sites/{site_id}/visitors", get(list_visitors))
        .route(
            "/api/sites/{site_id}/visitors/{visitor_id}",
            get(visitor_timeline),
        )
        .route("/api/sites/{site_id}/events", get(custom_events))
        .route(
            "/api/sites/{site_id}/goals",
            get(list_goals).post(create_goal),
        )
        .route("/api/sites/{site_id}/conversions", get(conversions))
        .route("/api/sites/{site_id}/goals/{goal_id}", delete(delete_goal))
        .route("/api/sites/{site_id}/export.csv", get(export_csv))
        .route("/api/sites/{site_id}/stream", get(stream))
        .route(
            "/api/collect/{write_key}",
            get(collect_test).post(collect).options(collect_options),
        )
        .route(
            "/api/e/{write_key}",
            get(collect_test).post(collect).options(collect_options),
        )
        .route("/api/ingest", post(server_collect))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<Body>| {
                // Log route templates, never bearer tokens embedded in share URLs.
                let route = request
                    .extensions()
                    .get::<axum::extract::MatchedPath>()
                    .map_or("unknown", |path| path.as_str());
                tracing::debug_span!("request", method = %request.method(), route)
            }),
        )
        .with_state(state)
}
async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let revision = state.revision.as_deref().map(String::as_str);
    (
        StatusCode::OK,
        Json(json!({"status":"ok","revision":revision})),
    )
}

const OPENAPI_JSON: &str = include_str!("../../docs/openapi.json");
async fn openapi_document() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/vnd.oai.openapi+json")],
        OPENAPI_JSON,
    )
}

async fn scalar_docs() -> Redirect {
    Redirect::temporary("/docs/api")
}

async fn ready(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    sqlx::query("SELECT 1").execute(&state.pool).await?;
    Ok(Json(json!({"status":"ready"})))
}

/// Idle sign-ins stay valid this long; every refresh extends them.
const SESSION_IDLE_DAYS: i64 = 30;
/// Even an active sign-in must re-enter credentials after this long.
const SESSION_MAX_DAYS: i64 = 365;
/// A passkey check counts as MFA for this long (admin portal, passkey management).
const MFA_WINDOW_HOURS: i64 = 12;
/// A rotated refresh token replayed within this window is a benign race between tabs.
const REFRESH_REUSE_GRACE_SECONDS: i64 = 60;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionTokens {
    token: String,
    refresh_token: String,
    expires_in: i64,
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(255).collect())
}

/// Starts a revocable sign-in session and returns its access and refresh tokens.
/// Locks the account row and confirms it is enabled. Taken before issuing any credential so
/// issuance serializes with disabling (which locks the same row before revoking access):
/// either the disable waits and then revokes the new credential, or issuance sees it.
/// `exclusive` is for transactions that go on to update the account row.
async fn lock_enabled_user(
    tx: &mut Transaction<'_, Postgres>,
    user: Uuid,
    exclusive: bool,
) -> Result<(), ApiError> {
    let sql = if exclusive {
        "SELECT disabled_at IS NULL FROM users WHERE id=$1 FOR NO KEY UPDATE"
    } else {
        "SELECT disabled_at IS NULL FROM users WHERE id=$1 FOR SHARE"
    };
    let enabled: Option<bool> = sqlx::query_scalar(sql)
        .bind(user)
        .fetch_optional(&mut **tx)
        .await?;
    if enabled == Some(true) {
        Ok(())
    } else {
        Err(ApiError::Unauthorized)
    }
}

async fn create_session(
    state: &AppState,
    user: Uuid,
    method: &str,
    headers: &HeaderMap,
) -> Result<SessionTokens, ApiError> {
    let mut tx = state.pool.begin().await?;
    let tokens = create_session_in(&mut tx, state, user, method, headers).await?;
    tx.commit().await?;
    Ok(tokens)
}

/// Starts a session inside `tx`, so callers can make it atomic with their own checks.
async fn create_session_in(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    user: Uuid,
    method: &str,
    headers: &HeaderMap,
) -> Result<SessionTokens, ApiError> {
    lock_enabled_user(tx, user, true).await?;
    let refresh_token = generate_refresh_token();
    let session: Uuid = sqlx::query_scalar(
        "INSERT INTO user_sessions(user_id,refresh_token_hash,auth_method,mfa_verified_at,user_agent,expires_at)
         VALUES($1,$2,$3,CASE WHEN $3='passkey' THEN now() END,$4,now()+make_interval(days=>$5))
         RETURNING id",
    )
    .bind(user)
    .bind(hash_api_token(&refresh_token))
    .bind(method)
    .bind(user_agent(headers))
    .bind(SESSION_IDLE_DAYS as i32)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query("UPDATE users SET last_login_at=now() WHERE id=$1")
        .bind(user)
        .execute(&mut **tx)
        .await?;
    session_tokens(state, user, session, refresh_token)
}

fn session_tokens(
    state: &AppState,
    user: Uuid,
    session: Uuid,
    refresh_token: String,
) -> Result<SessionTokens, ApiError> {
    Ok(SessionTokens {
        token: issue_session_token(
            user,
            session,
            &state.jwt_secret,
            state.access_token_ttl_seconds,
        )
        .map_err(|_| ApiError::Internal)?,
        refresh_token,
        expires_in: state.access_token_ttl_seconds,
    })
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Credentials>,
) -> Result<impl IntoResponse, ApiError> {
    validate_credentials(&input)?;
    let hash = hash_password_async(input.password)
        .await
        .map_err(|_| ApiError::Internal)?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO users(email,password_hash) VALUES(lower($1),$2) RETURNING id",
    )
    .bind(input.email.trim())
    .bind(hash)
    .fetch_one(&state.pool)
    .await
    .map_err(map_conflict)?;
    let tokens = create_session(&state, id, "password", &headers).await?;
    Ok((StatusCode::CREATED, Json(tokens)))
}

/// Checks an email and password. Unknown, wrong, and disabled accounts look identical.
async fn authenticate_password(
    state: &AppState,
    email: &str,
    password: &str,
) -> Result<Uuid, ApiError> {
    let email = email.trim().to_lowercase();
    if password.len() > 1024 || !state.login_limiter.check(&email) {
        return Err(ApiError::RateLimited);
    }
    let row: Option<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT id,password_hash,disabled_at IS NOT NULL FROM users WHERE email=lower($1)",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await?;
    let Some((id, hash, disabled)) = row else {
        // Spend comparable time so unknown emails are not distinguishable by latency.
        let _ = hash_password_async(password.to_owned()).await;
        return Err(ApiError::Unauthorized);
    };
    if !verify_password_async(password.to_owned(), hash)
        .await
        .map_err(|_| ApiError::Unauthorized)?
        || disabled
    {
        return Err(ApiError::Unauthorized);
    }
    Ok(id)
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Credentials>,
) -> Result<Json<SessionTokens>, ApiError> {
    let id = authenticate_password(&state, &input.email, &input.password).await?;
    Ok(Json(
        create_session(&state, id, "password", &headers).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshInput {
    refresh_token: String,
}

/// Exchanges a refresh token for a new access token and a rotated refresh token.
async fn refresh_session(
    State(state): State<AppState>,
    Json(input): Json<RefreshInput>,
) -> Result<Json<SessionTokens>, ApiError> {
    if input.refresh_token.len() > 128 {
        return Err(ApiError::Unauthorized);
    }
    let presented = hash_api_token(&input.refresh_token);
    let mut tx = state.pool.begin().await?;
    // Lock order matches disabling an account: the user row, then its sessions.
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM user_sessions WHERE refresh_token_hash=$1")
            .bind(&presented)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(owner) = owner {
        lock_enabled_user(&mut tx, owner, false).await?;
    }
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT s.id,s.user_id FROM user_sessions s JOIN users u ON u.id=s.user_id
         WHERE s.refresh_token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>now()
           AND u.disabled_at IS NULL
         FOR UPDATE OF s",
    )
    .bind(&presented)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((session, user)) = row else {
        // Any rotated-out token replayed after the grace window means it leaked: end the
        // session. Inside the window it is most likely two tabs racing, so only refuse it.
        sqlx::query(
            "UPDATE user_sessions s SET revoked_at=now()
             FROM user_session_used_tokens t
             WHERE t.token_hash=$1 AND t.session_id=s.id AND s.revoked_at IS NULL
               AND t.used_at < now()-make_interval(secs=>$2)",
        )
        .bind(&presented)
        .bind(REFRESH_REUSE_GRACE_SECONDS as f64)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Err(ApiError::Unauthorized);
    };
    sqlx::query("INSERT INTO user_session_used_tokens(token_hash,session_id) VALUES($1,$2)")
        .bind(&presented)
        .bind(session)
        .execute(&mut *tx)
        .await?;
    let refresh_token = generate_refresh_token();
    sqlx::query(
        "UPDATE user_sessions SET refresh_token_hash=$2, last_used_at=now(),
           expires_at=LEAST(now()+make_interval(days=>$3), created_at+make_interval(days=>$4))
         WHERE id=$1",
    )
    .bind(session)
    .bind(hash_api_token(&refresh_token))
    .bind(SESSION_IDLE_DAYS as i32)
    .bind(SESSION_MAX_DAYS as i32)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(session_tokens(&state, user, session, refresh_token)?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct LogoutInput {
    refresh_token: Option<String>,
}

/// Ends a session identified by its access token or, when that has already expired, by its
/// current refresh token. Signing out always succeeds so a stale client can clear itself.
async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Option<Json<LogoutInput>>,
) -> Result<StatusCode, ApiError> {
    let Json(input) = body.unwrap_or_default();
    if let Some(session) = match bearer(&headers) {
        Ok(value) if !value.starts_with("slyt_") => authenticate_jwt(&state, value)
            .await
            .ok()
            .and_then(|signed_in| signed_in.session_id),
        _ => None,
    } {
        sqlx::query("UPDATE user_sessions SET revoked_at=now() WHERE id=$1 AND revoked_at IS NULL")
            .bind(session)
            .execute(&state.pool)
            .await?;
    }
    if let Some(refresh_token) = input.refresh_token.filter(|value| value.len() <= 128) {
        sqlx::query(
            "UPDATE user_sessions SET revoked_at=now() WHERE refresh_token_hash=$1 AND revoked_at IS NULL",
        )
        .bind(hash_api_token(&refresh_token))
        .execute(&state.pool)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Whether this sign-in session proved a passkey recently enough to count as MFA.
async fn session_mfa_verified(pool: &PgPool, session: Option<Uuid>) -> Result<bool, ApiError> {
    let Some(session) = session else {
        return Ok(false);
    };
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM user_sessions
         WHERE id=$1 AND mfa_verified_at > now()-make_interval(hours=>$2))",
    )
    .bind(session)
    .bind(MFA_WINDOW_HOURS as i32)
    .fetch_one(pool)
    .await?)
}

async fn me(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    // API tokens have no session; JWTs carry one.
    let session = bearer(&headers)
        .ok()
        .filter(|value| !value.starts_with("slyt_"))
        .and_then(|value| verify_token(value, &state.jwt_secret).ok())
        .and_then(|claims| claims.sid);
    let row: (Uuid, String, DateTime<Utc>, bool, i64) = sqlx::query_as(
        "SELECT id,email,created_at,is_admin,(SELECT count(*) FROM user_passkeys WHERE user_id=users.id)
         FROM users WHERE id=$1",
    )
    .bind(user)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(ApiError::Unauthorized)?;
    let mfa = session_mfa_verified(&state.pool, session).await?;
    Ok(Json(json!({
        "id": row.0, "email": row.1, "createdAt": row.2,
        "isAdmin": row.3, "passkeyCount": row.4, "mfaVerified": mfa,
    })))
}

async fn create_api_token(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Json(input): Json<ApiTokenInput>,
) -> Result<impl IntoResponse, ApiError> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::BadRequest(
            "token name must contain between 1 and 100 characters".into(),
        ));
    }
    let days = input.expires_in_days.unwrap_or(365);
    if !(1..=3650).contains(&days) {
        return Err(ApiError::BadRequest(
            "expiresInDays must be between 1 and 3650".into(),
        ));
    }
    let scopes =
        validate_scopes(&input.scopes).map_err(|message| ApiError::BadRequest(message.into()))?;
    let site_ids = validate_site_selection(input.site_ids.as_deref(), input.all_sites)
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    if let Some(ids) = &site_ids {
        // Only sites the account can access now; an unknown ID is refused rather than kept.
        let accessible: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM site_memberships WHERE user_id=$1 AND site_id=ANY($2)",
        )
        .bind(user)
        .bind(ids)
        .fetch_one(&state.pool)
        .await?;
        if accessible != ids.len() as i64 {
            return Err(ApiError::BadRequest(
                "siteIds may only list sites you can access".into(),
            ));
        }
    }
    let token = generate_api_token();
    let token_prefix: String = token.chars().take(12).collect();
    let expires_at = Utc::now() + ChronoDuration::days(days);
    let row: (Uuid, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO api_tokens(user_id,name,token_hash,token_prefix,expires_at,scopes,site_ids)
         VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id,created_at",
    )
    .bind(user)
    .bind(name)
    .bind(hash_api_token(&token))
    .bind(&token_prefix)
    .bind(expires_at)
    .bind(&scopes)
    .bind(&site_ids)
    .fetch_one(&state.pool)
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(ApiTokenCreated {
            id: row.0,
            name: name.to_owned(),
            token_prefix,
            scopes,
            all_sites: site_ids.is_none(),
            site_ids,
            token,
            expires_at,
            created_at: row.1,
        }),
    ))
}

/// A key's recent activity, newest first. Argument values are never returned, only their names.
async fn api_token_activity(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(token): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let key: Option<(String, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT name,revoked_at FROM api_tokens WHERE id=$1 AND user_id=$2")
            .bind(token)
            .bind(user)
            .fetch_optional(&state.pool)
            .await?;
    let (name, revoked_at) = key.ok_or(ApiError::NotFound)?;
    type ActivityRow = (DateTime<Utc>, String, Option<Uuid>, String, Value);
    let rows: Vec<ActivityRow> = sqlx::query_as(
        "SELECT created_at,action,site_id,outcome,input FROM agent_audit_log
         WHERE api_token_id=$1 AND user_id=$2 ORDER BY created_at DESC, id DESC LIMIT 200",
    )
    .bind(token)
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "tokenId": token,
        "name": name,
        "revoked": revoked_at.is_some(),
        "revokedAt": revoked_at,
        "events": rows.into_iter().map(|(at, action, site, outcome, input)| {
            let (action, input) = if matches!(outcome.as_str(), "allowed" | "denied") && action.contains(" /api/") {
                (action.as_str(), json!({}))
            } else {
                redacted_tool(&action, &input)
            };
            json!({
                "at": at, "action": action, "siteId": site, "outcome": outcome,
                "argumentKeys": argument_keys(&input),
            })
        }).collect::<Vec<_>>(),
    })))
}

async fn list_api_tokens(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Json<Vec<ApiTokenSummary>>, ApiError> {
    let tokens = sqlx::query_as(
        "SELECT id,name,token_prefix,scopes,site_ids,site_ids IS NULL AS all_sites,
           last_used_at,expires_at,created_at
         FROM api_tokens WHERE user_id=$1 AND revoked_at IS NULL AND expires_at>now()
         ORDER BY created_at DESC",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(tokens))
}

async fn revoke_api_token(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(token): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let result = sqlx::query(
        "UPDATE api_tokens SET revoked_at=now() WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL",
    )
    .bind(token)
    .bind(user)
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_current_api_token(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| value.starts_with("slyt_"))
        .ok_or(ApiError::Unauthorized)?;
    let result = sqlx::query(
        "UPDATE api_tokens SET revoked_at=now() WHERE user_id=$1 AND token_hash=$2 AND revoked_at IS NULL",
    )
    .bind(user)
    .bind(hash_api_token(token))
    .execute(&state.pool)
    .await?;
    if result.rows_affected() == 1 {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::Unauthorized)
    }
}

fn validate_credentials(value: &Credentials) -> Result<(), ApiError> {
    if !value.email.contains('@')
        || value.password.chars().count() < 12
        || value.password.len() > 1024
        || value.email.len() > 320
    {
        return Err(ApiError::BadRequest(
            "valid email and password of at least 12 characters required".into(),
        ));
    }
    Ok(())
}
fn map_conflict(error: sqlx::Error) -> ApiError {
    if matches!(&error, sqlx::Error::Database(db) if db.is_unique_violation()) {
        ApiError::BadRequest("resource already exists".into())
    } else {
        ApiError::Database(error)
    }
}

async fn require_site(pool: &PgPool, user: Uuid, site: Uuid, write: bool) -> Result<(), ApiError> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role::text FROM site_memberships WHERE site_id=$1 AND user_id=$2",
    )
    .bind(site)
    .bind(user)
    .fetch_optional(pool)
    .await?;
    match role.as_deref() {
        None => Err(ApiError::NotFound),
        Some("viewer") if write => Err(ApiError::Forbidden),
        Some(_) => Ok(()),
    }
}
async fn list_sites(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Value>>, ApiError> {
    let user = caller.user_id;
    let sites: Vec<Site> = sqlx::query_as("SELECT s.id,s.name,s.domain,s.timezone,s.allowed_origins,s.retention_days,s.write_key,s.server_write_key,s.proxy_key,s.anti_adblock_server,s.anti_adblock_js_path,s.anti_adblock_beacon_path,s.icon_mode,s.icon_background,s.icon_background_end,s.icon_foreground,s.icon_updated_at,s.internal_domains,s.excluded_paths,s.heatmap_paths,s.created_at FROM sites s JOIN site_memberships m ON m.site_id=s.id WHERE m.user_id=$1 AND ($2::uuid[] IS NULL OR s.id=ANY($2)) ORDER BY s.created_at").bind(user).bind(&caller.site_ids).fetch_all(&state.pool).await?;
    let roles: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT site_id,role::text FROM site_memberships WHERE user_id=$1",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .collect();
    Ok(Json(
        sites
            .into_iter()
            .map(|site| {
                let admin = roles
                    .get(&site.id)
                    .is_some_and(|role| role_manages_site(role));
                site_response(site, admin && caller.may_receive_site_keys())
            })
            .collect(),
    ))
}

/// Owners and admins manage a site's keys; viewers only read its analytics.
fn role_manages_site(role: &str) -> bool {
    matches!(role, "owner" | "admin")
}

/// Last four characters of a key, so a key can be recognized without being shown.
fn site_key_hint(key: Uuid) -> String {
    let key = key.to_string();
    format!("…{}", &key[key.len() - 4..])
}

/// A site as returned by the read endpoints. `serverWriteKey` and `proxyKey` are included only
/// when `include_keys` (an owner or admin, and for API tokens the `sites:write` scope); the
/// hints are always present.
fn site_response(site: Site, include_keys: bool) -> Value {
    let server_hint = site_key_hint(site.server_write_key);
    let proxy_hint = site_key_hint(site.proxy_key);
    let mut value = serde_json::to_value(site).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        if !include_keys {
            object.remove("serverWriteKey");
            object.remove("proxyKey");
        }
        object.insert("serverWriteKeyHint".into(), json!(server_hint));
        object.insert("proxyKeyHint".into(), json!(proxy_hint));
        object.insert("canManageKeys".into(), json!(include_keys));
    }
    value
}

async fn create_site(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(mut input): Json<SiteInput>,
) -> Result<impl IntoResponse, ApiError> {
    validate_site(&input)?;
    input.domain = canonical_domain(&input.domain)?;
    let mut tx = state.pool.begin().await?;
    billing_routes::ensure_site_allowance(&state, &mut tx, user).await?;
    let site: Site = sqlx::query_as("INSERT INTO sites(name,domain,timezone,allowed_origins,retention_days) VALUES($1,$2,$3,$4,$5) RETURNING id,name,domain,timezone,allowed_origins,retention_days,write_key,server_write_key,proxy_key,anti_adblock_server,anti_adblock_js_path,anti_adblock_beacon_path,icon_mode,icon_background,icon_background_end,icon_foreground,icon_updated_at,internal_domains,excluded_paths,heatmap_paths,created_at")
        .bind(input.name)
        .bind(input.domain)
        .bind(input.timezone)
        .bind(input.allowed_origins)
        .bind(input.retention_days)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_conflict)?;
    sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2,'owner')")
        .bind(site.id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(site)))
}

/// `POST /api/sites/ensure`. A reused site may belong to the caller only as a viewer, so the
/// response follows the read endpoints: secret keys only for owners and admins.
async fn ensure_site_route(
    State(state): State<AppState>,
    caller: Caller,
    input: Json<SiteInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (status, Json(ensured)) =
        ensure_site(State(state.clone()), CurrentUser(caller.user_id), input).await?;
    let role = site_role(&state.pool, caller.user_id, ensured.site.id).await?;
    let include_keys = role_manages_site(&role) && caller.may_receive_site_keys();
    Ok((
        status,
        Json(json!({
            "created": ensured.created,
            "site": site_response(ensured.site, include_keys),
        })),
    ))
}

async fn ensure_site(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(mut input): Json<SiteInput>,
) -> Result<(StatusCode, Json<EnsureSiteResponse>), ApiError> {
    validate_site(&input)?;
    input.domain = canonical_domain(&input.domain)?;
    // Collection rejects every origin not on the list, so an empty list would silently drop all
    // traffic. Default to the site's own domain.
    if input.allowed_origins.is_empty() {
        input.allowed_origins = default_allowed_origins(&input.domain);
    }
    let mut tx = state.pool.begin().await?;
    if state.billing.is_some() {
        billing_routes::lock_account_sites(&mut tx, user).await?;
    }
    let inserted: Option<Site> = sqlx::query_as(
        "INSERT INTO sites(name,domain,timezone,allowed_origins,retention_days) VALUES($1,$2,$3,$4,$5) ON CONFLICT (lower(domain)) DO NOTHING RETURNING id,name,domain,timezone,allowed_origins,retention_days,write_key,server_write_key,proxy_key,anti_adblock_server,anti_adblock_js_path,anti_adblock_beacon_path,icon_mode,icon_background,icon_background_end,icon_foreground,icon_updated_at,internal_domains,excluded_paths,heatmap_paths,created_at",
    )
    .bind(&input.name)
    .bind(&input.domain)
    .bind(&input.timezone)
    .bind(&input.allowed_origins)
    .bind(input.retention_days)
    .fetch_optional(&mut *tx)
    .await?;
    let (created, site) = if let Some(site) = inserted {
        // Reusing an existing site is always allowed; only a new one counts against the plan.
        // Returning here drops the transaction, rolling back the inserted site.
        billing_routes::ensure_site_allowance(&state, &mut tx, user).await?;
        sqlx::query("INSERT INTO site_memberships(site_id,user_id,role) VALUES($1,$2,'owner')")
            .bind(site.id)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        (true, site)
    } else {
        let site = sqlx::query_as(
            "SELECT s.id,s.name,s.domain,s.timezone,s.allowed_origins,s.retention_days,s.write_key,s.server_write_key,s.proxy_key,s.anti_adblock_server,s.anti_adblock_js_path,s.anti_adblock_beacon_path,s.icon_mode,s.icon_background,s.icon_background_end,s.icon_foreground,s.icon_updated_at,s.internal_domains,s.excluded_paths,s.heatmap_paths,s.created_at FROM sites s JOIN site_memberships m ON m.site_id=s.id WHERE m.user_id=$1 AND lower(s.domain)=lower($2)",
        )
        .bind(user)
        .bind(&input.domain)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::BadRequest("domain is already managed by another account".into()))?;
        (false, site)
    };
    let mut site = site;
    // Repair a reused site left with no allowed origins (it could not collect anything).
    if !created
        && site.allowed_origins.is_empty()
        && require_site(&state.pool, user, site.id, true).await.is_ok()
    {
        sqlx::query("UPDATE sites SET allowed_origins=$2,updated_at=now() WHERE id=$1")
            .bind(site.id)
            .bind(&input.allowed_origins)
            .execute(&mut *tx)
            .await?;
        site.allowed_origins = input.allowed_origins.clone();
    }
    tx.commit().await?;
    if !created {
        state.invalidate_site_collect_cache(site.id);
    }
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(EnsureSiteResponse { created, site })))
}

fn validate_site(input: &SiteInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty()
        || input.domain.trim().is_empty()
        || !(1..=3650).contains(&input.retention_days)
    {
        return Err(ApiError::BadRequest("invalid site".into()));
    }
    canonical_domain(&input.domain)?;
    input
        .timezone
        .parse::<chrono_tz::Tz>()
        .map_err(|_| ApiError::BadRequest("invalid timezone".into()))?;
    for origin in &input.allowed_origins {
        let parsed =
            Url::parse(origin).map_err(|_| ApiError::BadRequest("invalid origin".into()))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.path() != "/" {
            return Err(ApiError::BadRequest(
                "origins must contain scheme and host only".into(),
            ));
        }
    }
    Ok(())
}

fn default_allowed_origins(domain: &str) -> Vec<String> {
    if domain == "localhost" {
        return vec!["http://localhost".into()];
    }
    let mut origins = vec![format!("https://{domain}")];
    match domain.strip_prefix("www.") {
        Some(apex) => origins.push(format!("https://{apex}")),
        None => origins.push(format!("https://www.{domain}")),
    }
    origins
}

fn canonical_domain(value: &str) -> Result<String, ApiError> {
    let value = value.trim().trim_end_matches('.');
    if value.contains("://") || value.chars().any(char::is_whitespace) {
        return Err(ApiError::BadRequest("invalid domain".into()));
    }
    let parsed = Url::parse(&format!("https://{value}"))
        .map_err(|_| ApiError::BadRequest("invalid domain".into()))?;
    let host = parsed
        .host_str()
        .filter(|_| parsed.port().is_none() && parsed.path() == "/")
        .filter(|host| host.contains('.') || *host == "localhost")
        .ok_or_else(|| ApiError::BadRequest("invalid domain".into()))?;
    Ok(host.to_ascii_lowercase())
}

/// Sets the extra hosts whose referrals count as internal navigation (the site's own domain
/// and its subdomains always do). Owners and admins only.
async fn update_internal_domains(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<InternalDomainsInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    if input.domains.len() > 50 {
        return Err(ApiError::BadRequest(
            "at most 50 internal domains are allowed".into(),
        ));
    }
    let mut domains = Vec::new();
    for domain in &input.domains {
        // A bare host only: no credentials, path, query or fragment to silently drop.
        let invalid =
            || ApiError::BadRequest(format!("{domain} is not a domain such as app.example.com"));
        if !domain
            .trim()
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        {
            return Err(invalid());
        }
        let domain = canonical_domain(domain).map_err(|_| {
            ApiError::BadRequest(format!("{domain} is not a domain such as app.example.com"))
        })?;
        // DNS labels: 1 to 63 characters, not starting or ending with a hyphen.
        if domain.len() > 253
            || domain.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
            })
        {
            return Err(invalid());
        }
        if !domains.contains(&domain) {
            domains.push(domain);
        }
    }
    sqlx::query("UPDATE sites SET internal_domains=$2,updated_at=now() WHERE id=$1")
        .bind(site)
        .bind(&domains)
        .execute(&state.pool)
        .await?;
    Ok(Json(fetch_site(&state.pool, site).await?))
}

/// Sets the path patterns whose events the site never collects. Owners and admins only.
async fn update_excluded_paths(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<ExcludedPathsInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    if input.paths.len() > MAX_EXCLUDED_PATHS {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_EXCLUDED_PATHS} excluded paths are allowed"
        )));
    }
    let mut paths = Vec::new();
    for path in &input.paths {
        let path = normalize_path_pattern(path)
            .map_err(|message| ApiError::BadRequest(format!("{path}: {message}")))?;
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    sqlx::query("UPDATE sites SET excluded_paths=$2,updated_at=now() WHERE id=$1")
        .bind(site)
        .bind(&paths)
        .execute(&state.pool)
        .await?;
    state.invalidate_site_collect_cache(site);
    Ok(Json(fetch_site(&state.pool, site).await?))
}

/// Hosts whose referrals are internal navigation for a site: its domain (without a leading
/// www.) and its configured internal domains. Subdomains of each also match.
async fn internal_referrer_hosts(pool: &PgPool, site: Uuid) -> Result<Vec<String>, ApiError> {
    let (domain, extra): (String, Vec<String>) =
        sqlx::query_as("SELECT domain,internal_domains FROM sites WHERE id=$1")
            .bind(site)
            .fetch_one(pool)
            .await?;
    let domain = domain.to_ascii_lowercase();
    let domain = domain.strip_prefix("www.").unwrap_or(&domain).to_owned();
    Ok(std::iter::once(domain).chain(extra).collect())
}

async fn get_site(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let role = site_role(&state.pool, caller.user_id, site).await?;
    let include_keys = role_manages_site(&role) && caller.may_receive_site_keys();
    Ok(Json(site_response(
        fetch_site(&state.pool, site).await?,
        include_keys,
    )))
}

async fn site_role(pool: &PgPool, user: Uuid, site: Uuid) -> Result<String, ApiError> {
    sqlx::query_scalar("SELECT role::text FROM site_memberships WHERE site_id=$1 AND user_id=$2")
        .bind(site)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(ApiError::NotFound)
}

/// A site's keys for its owners and admins (API tokens need `sites:write`, as for any POST).
/// The read endpoints omit the secret ones for everyone else.
async fn site_keys(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let (write_key, server_write_key, proxy_key): (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT write_key,server_write_key,proxy_key FROM sites WHERE id=$1")
            .bind(site)
            .fetch_one(&state.pool)
            .await?;
    Ok(Json(json!({
        "writeKey": write_key,
        "serverWriteKey": server_write_key,
        "proxyKey": proxy_key,
    })))
}
async fn fetch_site(pool: &PgPool, id: Uuid) -> Result<Site, ApiError> {
    sqlx::query_as("SELECT id,name,domain,timezone,allowed_origins,retention_days,write_key,server_write_key,proxy_key,anti_adblock_server,anti_adblock_js_path,anti_adblock_beacon_path,icon_mode,icon_background,icon_background_end,icon_foreground,icon_updated_at,internal_domains,excluded_paths,heatmap_paths,created_at FROM sites WHERE id=$1").bind(id).fetch_optional(pool).await?.ok_or(ApiError::NotFound)
}
async fn update_site(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(mut i): Json<SiteInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    validate_site(&i)?;
    i.domain = canonical_domain(&i.domain)?;
    let mut tx = state.pool.begin().await?;
    let previous: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR UPDATE")
        .bind(site)
        .fetch_one(&mut *tx)
        .await?;
    let domain_changed = previous != i.domain;
    sqlx::query("UPDATE sites SET name=$2,domain=$3,timezone=$4,allowed_origins=$5,retention_days=$6,updated_at=now() WHERE id=$1")
        .bind(site)
        .bind(i.name)
        .bind(&i.domain)
        .bind(i.timezone)
        .bind(i.allowed_origins)
        .bind(i.retention_days)
        .execute(&mut *tx)
        .await
        .map_err(map_conflict)?;
    if domain_changed {
        // The matched Bing site and its metrics belong to the old domain.
        sqlx::query(
            "UPDATE bing_webmaster_integrations
             SET site_url=NULL,last_synced_at=NULL,updated_at=now(),
                 last_error='The site domain changed. Connect Bing Webmaster Tools again to match the new domain.'
             WHERE site_id=$1",
        )
        .bind(site)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
            .bind(site)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    state.invalidate_site_collect_cache(site);
    Ok(Json(fetch_site(&state.pool, site).await?))
}

async fn update_site_icon(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<SiteIconInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    if !matches!(input.mode.as_str(), "initials" | "favicon") {
        return Err(ApiError::BadRequest(
            "mode must be initials or favicon".into(),
        ));
    }
    let color =
        |value| normalize_color(value).map_err(|message| ApiError::BadRequest(message.into()));
    let background = color(input.background)?;
    let background_end = color(input.background_end)?;
    let foreground = color(input.foreground)?;
    // Choosing (or re-saving) favicon mode fetches a fresh copy; if no complete image can be
    // fetched the save fails and the previous icon and settings stay as they were.
    // Fetch over the network first, then store the icon, its cache version, and the settings
    // together so a failure never leaves a new image behind an old version (or half a save).
    let icon = if input.mode == "favicon" {
        let domain = fetch_site(&state.pool, site).await?.domain;
        Some(fetch_favicon(&domain).await.map_err(|error| {
            ApiError::BadRequest(format!("couldn't load a favicon for {domain}: {error}"))
        })?)
    } else {
        None
    };
    let mut tx = state.pool.begin().await?;
    if let Some(icon) = icon {
        sqlx::query(
            "INSERT INTO site_icons(site_id,content_type,body,source_url) VALUES($1,$2,$3,$4)
             ON CONFLICT (site_id) DO UPDATE SET content_type=$2,body=$3,source_url=$4,fetched_at=now()",
        )
        .bind(site)
        .bind(icon.content_type)
        .bind(icon.body)
        .bind(icon.source_url)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE sites SET icon_updated_at=now() WHERE id=$1")
            .bind(site)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "UPDATE sites SET icon_mode=$2,icon_background=$3,icon_background_end=$4,icon_foreground=$5,updated_at=now() WHERE id=$1",
    )
    .bind(site)
    .bind(input.mode)
    .bind(background)
    .bind(background_end)
    .bind(foreground)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    state.invalidate_site_collect_cache(site);
    Ok(Json(fetch_site(&state.pool, site).await?))
}

/// The stored favicon. Public like the favicon itself, so a plain <img> can load it; SVGs are
/// sandboxed so they can never run script on this origin.
async fn get_site_icon(
    State(state): State<AppState>,
    Path(site): Path<Uuid>,
) -> Result<Response, ApiError> {
    let (content_type, body): (String, Vec<u8>) =
        sqlx::query_as("SELECT content_type,body FROM site_icons WHERE site_id=$1")
            .bind(site)
            .fetch_optional(&state.pool)
            .await?
            .ok_or(ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=86400".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".into(),
            ),
        ],
        body,
    )
        .into_response())
}

async fn update_anti_adblock(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<AntiAdblockInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    input
        .validate()
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    sqlx::query(
        "UPDATE sites SET anti_adblock_server=$2,anti_adblock_js_path=$3,anti_adblock_beacon_path=$4,updated_at=now() WHERE id=$1",
    )
    .bind(site)
    .bind(input.server_type)
    .bind(input.js_path)
    .bind(input.beacon_path)
    .execute(&state.pool)
    .await?;
    Ok(Json(fetch_site(&state.pool, site).await?))
}

async fn get_collection_health(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<CollectionHealth>, ApiError> {
    require_site(&state.pool, user, site, false).await?;
    Ok(Json(collection_health(&state.pool, site).await?))
}

/// Trailing window whose event rate sets a site's expected cadence.
const CADENCE_WINDOW_MINUTES: i64 = 14 * 24 * 60;

async fn collection_health(pool: &PgPool, site: Uuid) -> Result<CollectionHealth, ApiError> {
    let mut health: CollectionHealth = sqlx::query_as(
        "SELECT COALESCE(accepted_total,0)::bigint accepted_total, \
         COALESCE(rejected_total,0)::bigint rejected_total, \
         last_accepted_at,last_rejected_at,last_rejection_code,last_tracker_version \
         FROM sites LEFT JOIN collection_health ON collection_health.site_id=sites.id \
         WHERE sites.id=$1",
    )
    .bind(site)
    .fetch_one(pool)
    .await?;
    // Reserve half of short retention periods for observing silence. Never estimate
    // a lower rate from a baseline that cleanup may already have partially deleted.
    let (window_events, window_minutes): (i64, i64) = sqlx::query_as(
        "WITH baseline AS (SELECT GREATEST(created_at, $3::timestamptz - \
            make_interval(mins => LEAST($2::int, retention_days * 720))) AS starts, \
            GREATEST(tracking_history_start, now() - make_interval(days => retention_days)) \
            AS cutoff FROM sites WHERE id=$1) \
         SELECT CASE WHEN starts < cutoff THEN 0 ELSE (SELECT count(*) FROM events \
            WHERE site_id=$1 AND occurred_at <= $3 AND occurred_at > starts) END, \
            GREATEST(1, (EXTRACT(EPOCH FROM $3::timestamptz - starts) / 60)::bigint) FROM baseline",
    )
    .bind(site)
    .bind(CADENCE_WINDOW_MINUTES as i32)
    .bind(health.last_accepted_at.unwrap_or_else(Utc::now))
    .fetch_one(pool)
    .await?;
    let now = Utc::now();
    let cadence = tracking_setup::assess_cadence(
        now,
        health.last_accepted_at,
        window_events,
        window_minutes,
        health.last_rejected_at,
        health.last_rejection_code.as_deref(),
    );
    health.cadence = Some(serde_json::to_value(cadence).map_err(|_| ApiError::Internal)?);
    Ok(health)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TrackerCheckInput {
    url: String,
}

/// Free public tracker detector (no account). Fetches one public HTTPS page through the
/// installation-check guard, scans it in memory and returns vendors, findings, limits and a
/// CTA. Nothing from the page is stored or logged; the client IP is used only as a hashed,
/// in-memory rate-limit key.
async fn public_tracker_check(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<TrackerCheckInput>,
) -> Result<Json<tracking_setup::detector::DetectorReport>, ApiError> {
    use sha2::{Digest, Sha256};
    let url =
        tracking_setup::detector::public_check_url(&input.url).map_err(ApiError::BadRequest)?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let ip = client_ip(&headers, peer.ip(), state.trust_proxy);
    let mut hasher = Sha256::new();
    hasher.update(state.identity_secret.as_slice());
    hasher.update(ip.to_string().as_bytes());
    let client_key: String = hasher.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let apex = host.strip_prefix("www.").unwrap_or(&host);
    if !state.detector_client_limiter.check(&client_key)
        || !state.detector_host_limiter.check(apex)
        || !state.detector_global_limiter.check("all")
    {
        return Err(ApiError::RateLimited);
    }
    let guard = tracking_setup::FetchGuard::for_site(&host);
    Ok(Json(tracking_setup::detector::scan_url(url, &guard).await))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InstallationCheckInput {
    /// Path on the site's own domain to inspect; defaults to the home page.
    path: Option<String>,
}

/// Largest page body inspected for the tracker tag.
const INSTALL_CHECK_MAX_BYTES: usize = 1024 * 1024;

/// Fetches the site's own page and first-party proxy routes (only on the site's domain, through
/// the destination guard) and reports what is wrong with the installation and how to fix it.
async fn installation_check(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site_id): Path<Uuid>,
    body: Option<Json<InstallationCheckInput>>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site_id, false).await?;
    let input = body.map(|Json(input)| input).unwrap_or_default();
    let path = input.path.unwrap_or_else(|| "/".into());
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.len() > 512
        || path.contains('?')
        || path
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '#')
    {
        return Err(ApiError::BadRequest(
            "path must be a path on the site's domain, such as /pricing".into(),
        ));
    }
    if !state.install_check_limiter.check(&site_id.to_string()) {
        return Err(ApiError::RateLimited);
    }
    let site = fetch_site(&state.pool, site_id).await?;
    let guard = tracking_setup::FetchGuard::for_site(&site.domain);
    let requested = Url::parse(&format!("https://{}{path}", site.domain))
        .map_err(|_| ApiError::BadRequest("invalid path".into()))?;
    let checked_at = Utc::now();
    let health = collection_health(&state.pool, site_id).await?;
    let page =
        tracking_setup::guarded_get(requested.clone(), &guard, INSTALL_CHECK_MAX_BYTES).await;
    let page = match page {
        Ok(page) if (200..300).contains(&page.status) => page,
        outcome => {
            let summary = match outcome {
                Ok(page) => format!("{} returned HTTP {}.", page.final_url, page.status),
                Err(error) => format!("Could not check {requested}: {error}."),
            };
            return Ok(Json(json!({
                "checkedAt": checked_at,
                "requestedUrl": requested,
                "finalUrl": null,
                "checks": [{
                    "id": "page",
                    "status": "fail",
                    "summary": summary,
                    "remedy": format!("Make sure https://{} is publicly reachable over HTTPS and redirects only to {} or its www. form; installation checks never follow redirects to other hosts or private addresses.", site.domain, site.domain),
                }],
                "cadence": health.cadence,
            })));
        }
    };
    if page.truncated {
        return Ok(Json(
            json!({"checkedAt":checked_at,"requestedUrl":requested,"finalUrl":page.final_url,"checks":[tracking_setup::incomplete_check("page")],"cadence":health.cadence}),
        ));
    }
    let origin = page.final_url.origin().ascii_serialization();
    let probe = |path: &str| {
        let path_is_script = path == site.anti_adblock_js_path;
        let expected_init = format!(
            r#"Slimlytics.init({{"writeKey":"{}","endpoint":"{}","appendWriteKey":false}})"#,
            site.write_key, site.anti_adblock_beacon_path
        );
        let guard = guard.clone();
        let url = Url::parse(&format!("{origin}{path}"));
        async move {
            let Ok(url) = url else {
                return tracking_setup::ProbeResponse {
                    error: Some("invalid URL".into()),
                    ..Default::default()
                };
            };
            match tracking_setup::guarded_get(url, &guard, 64 * 1024).await {
                Ok(fetched) if fetched.truncated && (200..300).contains(&fetched.status) => tracking_setup::ProbeResponse { truncated: true, ..Default::default() },
                Ok(fetched) if path_is_script && fetched.status == 200 && !fetched.body.contains(&expected_init) => tracking_setup::ProbeResponse {
                    error: Some("expected Slimlytics bootstrap not found; verify the proxy write key and beacon path".into()),
                    ..Default::default()
                },
                Ok(fetched) if !path_is_script && fetched.status == 200 && !matches_collection_probe(&fetched.body, site.write_key) => tracking_setup::ProbeResponse {
                    error: Some("collection response did not confirm this site's current write key".into()),
                    ..Default::default()
                },
                Ok(fetched) => tracking_setup::ProbeResponse {
                    redirected: fetched.redirected,
                    status: Some(fetched.status),
                    content_type: fetched.content_type,
                    truncated: false,
                    error: None,
                },
                Err(error) => tracking_setup::ProbeResponse {
                    error: Some(error),
                    ..Default::default()
                },
            }
        }
    };
    let (script, beacon) = tokio::join!(
        probe(&site.anti_adblock_js_path),
        probe(&site.anti_adblock_beacon_path)
    );
    let checks = tracking_setup::diagnose_page(&tracking_setup::PageProbe {
        site: &site,

        final_url: &page.final_url,
        html: &page.body,
        csp_header: page.csp.as_deref(),
        script: Some(script),
        beacon: Some(beacon),
        last_accepted_at: health.last_accepted_at,
        now: checked_at,
    });
    Ok(Json(json!({
        "checkedAt": checked_at,
        "requestedUrl": requested,
        "finalUrl": page.final_url,
        "checks": checks,
        "cadence": health.cadence,
    })))
}

async fn delete_site(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    sqlx::query("DELETE FROM sites WHERE id=$1")
        .bind(site)
        .execute(&state.pool)
        .await?;
    state.invalidate_site_collect_cache(site);
    Ok(StatusCode::NO_CONTENT)
}
async fn rotate_key(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<WriteKeyResponse>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let key:Uuid=sqlx::query_scalar("UPDATE sites SET write_key=gen_random_uuid(),updated_at=now() WHERE id=$1 RETURNING write_key").bind(site).fetch_one(&state.pool).await?;
    state.invalidate_site_collect_cache(site);
    Ok(Json(WriteKeyResponse { write_key: key }))
}

async fn rotate_server_key(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let key: Uuid = sqlx::query_scalar(
        "UPDATE sites SET server_write_key=gen_random_uuid(),updated_at=now() \
         WHERE id=$1 RETURNING server_write_key",
    )
    .bind(site)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({"serverWriteKey":key})))
}

/// Replace a site's proxy key, e.g. after it leaked. The old key stops vouching for forwarded
/// visitor IPs immediately; the site's proxy configuration must be updated with the new one.
async fn rotate_proxy_key(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let key: Uuid = sqlx::query_scalar(
        "UPDATE sites SET proxy_key=gen_random_uuid(),updated_at=now() \
         WHERE id=$1 RETURNING proxy_key",
    )
    .bind(site)
    .fetch_one(&state.pool)
    .await?;
    state.invalidate_site_collect_cache(site);
    Ok(Json(json!({"proxyKey":key})))
}

/// The visitor IP for a collected event. A site's first-party proxy connects from the
/// website's own server, so it forwards the visitor IP in `x-slimlytics-client-ip`, vouched for
/// by the site's proxy key. Without a matching key the header is ignored.
fn collection_ip(headers: &HeaderMap, peer: IpAddr, trust_proxy: bool, proxy_key: Uuid) -> IpAddr {
    let vouched = headers
        .get("x-slimlytics-proxy-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value.trim()).ok())
        .is_some_and(|key| constant_time_eq(key.as_bytes(), proxy_key.as_bytes()));
    if vouched {
        if let Some(ip) = headers
            .get("x-slimlytics-client-ip")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok())
        {
            return ip;
        }
    }
    client_ip(headers, peer, trust_proxy)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn client_ip(headers: &HeaderMap, peer: IpAddr, trust_proxy: bool) -> IpAddr {
    if trust_proxy {
        headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next())
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(peer)
    } else {
        peer
    }
}

fn collection_probe(key: Uuid) -> Value {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use sha2::{Digest, Sha256};
    let fingerprint = STANDARD.encode(Sha256::digest(key.as_bytes()));
    json!({"status":"ok", "keyFingerprint":fingerprint})
}

fn matches_collection_probe(body: &str, key: Uuid) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| {
        value["status"] == "ok"
            && value["keyFingerprint"] == collection_probe(key)["keyFingerprint"]
    })
}

#[test]
fn collection_probe_is_key_specific() {
    let key = Uuid::new_v4();
    let body = collection_probe(key).to_string();
    assert!(!body.contains(&key.to_string()));
    assert!(matches_collection_probe(&body, key));
    assert!(!matches_collection_probe(&body, Uuid::new_v4()));
    assert!(!matches_collection_probe(r#"{"status":"ok"}"#, key));
}

async fn collect_test(
    State(state): State<AppState>,
    Path(key): Path<Uuid>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let allowed = state
        .lookup_collect_site(key)
        .await?
        .ok_or(ApiError::NotFound)?
        .allowed_origins;
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if origin.is_some() && !origin_allowed(origin, &allowed) {
        return Err(ApiError::Forbidden);
    }
    let mut response_headers = HeaderMap::new();
    response_headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if let Some(origin) = origin {
        response_headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            origin
                .parse()
                .map_err(|_| ApiError::BadRequest("invalid origin".into()))?,
        );
        response_headers.insert(header::VARY, "Origin".parse().unwrap());
    }
    Ok((response_headers, Json(collection_probe(key))))
}

#[axum::debug_handler]
async fn collect(
    State(state): State<AppState>,
    Path(key): Path<Uuid>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<CollectInput>,
) -> Result<impl IntoResponse, ApiError> {
    let meta = state
        .lookup_collect_site(key)
        .await?
        .ok_or(ApiError::NotFound)?;
    let site = meta.id;
    let allowed = &meta.allowed_origins;
    let proxy_key = meta.proxy_key;
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let referer = headers.get(header::REFERER).and_then(|v| v.to_str().ok());
    if !collection_origin_allowed(origin, referer, allowed) {
        record_collection_rejection(&state.pool, site, "origin").await;
        return Err(ApiError::Forbidden);
    }
    let ip = collection_ip(&headers, peer.ip(), state.trust_proxy, proxy_key);
    if !state.limiter.check(&format!("{site}:{ip}")) {
        record_collection_rejection(&state.pool, site, "rate_limited").await;
        return Err(ApiError::RateLimited);
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let at = input.occurred_at.unwrap_or_else(Utc::now);
    if (at - Utc::now()).num_hours().abs() > 24 {
        return Err(ApiError::BadRequest(
            "occurred_at outside accepted window".into(),
        ));
    }
    if input.name.trim().is_empty()
        || input.name.chars().count() > 200
        || input.url.len() > 2048
        || input.referrer.as_ref().is_some_and(|v| v.len() > 2048)
        || input
            .title
            .as_ref()
            .is_some_and(|v| v.chars().count() > 500)
        || input.properties.to_string().len() > MAX_EVENT_PROPERTIES_BYTES
    {
        record_collection_rejection(&state.pool, site, "invalid_payload").await;
        return Err(ApiError::BadRequest("event payload too large".into()));
    }
    let clean = sanitize_url(&input.url).map_err(|_| ApiError::BadRequest("invalid url".into()))?;
    let parsed = Url::parse(&input.url).map_err(|_| ApiError::BadRequest("invalid url".into()))?;
    let mut response_headers = HeaderMap::new();
    if let Some(origin) = origin {
        response_headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            origin
                .parse()
                .map_err(|_| ApiError::BadRequest("invalid origin".into()))?,
        );
        response_headers.insert(header::VARY, "Origin".parse().unwrap());
    }
    let referrer = input
        .referrer
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(sanitize_url)
        .transpose()
        .map_err(|_| ApiError::BadRequest("invalid referrer".into()))?;
    let ref_host = referrer
        .as_deref()
        .and_then(|v| Url::parse(v).ok())
        .and_then(|v| v.host_str().map(str::to_owned));
    let (mut class, automation) = classify_traffic(ua, ip, &state.internal_ips);
    let client = client_metadata(ua);
    // Heuristics only refine human traffic; known crawlers keep bot_reason NULL, and internal
    // addresses stay internal.
    let mut bot_reason = if class == "human" {
        browser_bot_reason(&client, input.webdriver)
    } else {
        None
    };
    // A browser on a cloud or hosting network is likely automated (scrapers, form bots):
    // kept apart from people and from declared crawlers, with the provider as its name.
    let mut hosting = None;
    if class == "human" && bot_reason.is_none() {
        hosting = state
            .asn
            .as_ref()
            .and_then(|db| db.lookup(ip))
            .and_then(|(asn, organization)| hosting_network(asn, organization.as_deref()));
        if hosting.is_some() {
            bot_reason = Some("datacenter");
        }
    }
    if bot_reason.is_some() {
        class = "bot";
    }
    if !input.properties.is_object() {
        record_collection_rejection(&state.pool, site, "invalid_properties").await;
        return Err(ApiError::BadRequest("properties must be an object".into()));
    }
    // The site excludes this page: once the event is known to be valid, accept it (so the
    // tracker does not retry) but never store it.
    if path_excluded(&meta.excluded_paths, parsed.path()) {
        return Ok((response_headers, StatusCode::ACCEPTED));
    }
    // Heatmap reports only add to daily counters: never stored, streamed or billed as events.
    if input.name == crate::heatmaps::HEATMAP_EVENT {
        let Some(bins) = crate::heatmaps::parse_bins(&input.properties) else {
            record_collection_rejection(&state.pool, site, "invalid_heatmap").await;
            return Err(ApiError::BadRequest("invalid heatmap report".into()));
        };
        if class == "human"
            && input.privacy_control.is_none()
            && !headers.contains_key("sec-gpc")
            && headers.get_all("dnt").iter().all(|value| value == "0")
            && parsed.query().is_none()
            && parsed.fragment().is_none()
        {
            heatmap_routes::record(&state.pool, site, &parsed, &bins).await?;
        }
        return Ok((response_headers, StatusCode::ACCEPTED));
    }
    let ids = derive_ids(
        &state.identity_secret,
        &site.to_string(),
        &ip.to_string(),
        ua,
        at,
    );
    let privacy_mode = match input.privacy_control.as_deref() {
        None => "standard",
        Some("gpc") => "gpc",
        Some(_) => {
            record_collection_rejection(&state.pool, site, "invalid_privacy_control").await;
            return Err(ApiError::BadRequest("invalid privacyControl".into()));
        }
    };
    let tracker_version = input
        .tracker_version
        .as_deref()
        .filter(|value| {
            (1..=32).contains(&value.len())
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
        })
        .map(str::to_owned);
    if input.tracker_version.is_some() && tracker_version.is_none() {
        record_collection_rejection(&state.pool, site, "invalid_tracker_version").await;
        return Err(ApiError::BadRequest("invalid trackerVersion".into()));
    }
    let properties = if privacy_mode == "gpc" {
        json!({})
    } else {
        // Automatic tracker events keep only their allowlisted, sanitized properties.
        crate::privacy::sanitize_auto_event_properties(&input.name, input.properties)
    };
    let marketing = marketing_context(&properties);
    let title = if privacy_mode == "gpc" {
        None
    } else {
        input.title
    };
    let mut location = location_from_headers(&headers, state.trust_proxy)
        .or_else(|| state.geoip.as_ref().and_then(|geoip| geoip.lookup(ip)))
        .unwrap_or_default();
    if privacy_mode == "gpc" {
        location.region = None;
        location.city = None;
    }
    let device = if input.screen_width.is_some_and(|width| width < 768) {
        "mobile"
    } else {
        client.device_type
    };
    let (mut utm_source, mut utm_medium, mut utm_campaign, mut utm_term, mut utm_content) =
        (None, None, None, None, None);
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "utm_source" if utm_source.is_none() => utm_source = Some(v.into_owned()),
            "utm_medium" if utm_medium.is_none() => utm_medium = Some(v.into_owned()),
            "utm_campaign" if utm_campaign.is_none() => utm_campaign = Some(v.into_owned()),
            "utm_term" if utm_term.is_none() => utm_term = Some(v.into_owned()),
            "utm_content" if utm_content.is_none() => utm_content = Some(v.into_owned()),
            _ => {}
        }
    }
    let mut payload = json!({
        "type": input.name,
        "page": parsed.path(),
        "visitorId": ids.visitor_id,
        "country": location.country_code,
        "timestamp": at,
        "referrer": ref_host
    });
    // Take the shared goal advisory lock in its own statement before the CTE so that under
    // READ COMMITTED, if we wait on an exclusive goal-creation lock, the CTE gets a fresh
    // snapshot that sees the newly committed goal.
    let mut tx = state.pool.begin().await?;
    lock_site_goals(&mut tx, site, true).await?;
    // '/' separates browser keys from the server-ingest key alphabet. Never persist raw IDs.
    let source_id = input
        .event_id
        .as_deref()
        .filter(|id| {
            input.name == crate::web_vitals::WEB_VITAL_EVENT && (1..=128).contains(&id.len())
        })
        .map(|id| {
            use base64::{engine::general_purpose::STANDARD, Engine as _};
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(format!("{site}:{id}"));
            format!("vital/{}", STANDARD.encode(digest))
        });
    let inserted: Option<(Uuid, i64)> = sqlx::query_as(
        "WITH ev AS (
            INSERT INTO events(
              site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer,referrer_host,
              title,country_code,region,city,continent_code,device_type,browser,browser_version,os,
              os_version,utm_source,utm_medium,utm_campaign,utm_term,utm_content,revenue_amount,
              revenue_currency,content_id,content_type,content_author,automation_name,
              automation_category,properties,traffic_class,privacy_mode,tracker_version,bot_reason,source_event_id
            ) VALUES(
              $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,
              $22,$23,$24,$25::numeric,$26,$27,$28,$29,$30,$31,$32,$33::traffic_class,$34,$35,$36,$38
            ) ON CONFLICT(site_id,source_event_id) WHERE source_event_id IS NOT NULL
              DO NOTHING RETURNING id
         ), _gc AS (
            INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at)
            SELECT g.id,ev.id,$1,$3,$2
            FROM ev
            JOIN goals g ON g.site_id=$1 AND g.event_name=$5
              AND (g.path_pattern IS NULL OR $7 LIKE g.path_pattern)
            WHERE $33='human'
            ON CONFLICT DO NOTHING
         ), se AS (
            INSERT INTO stream_events(site_id,event_id,payload)
            SELECT $1,ev.id,jsonb_set($37,'{id}',to_jsonb(ev.id))
            FROM ev
            RETURNING id
         )
         SELECT ev.id,se.id FROM ev,se",
    )
    .bind(site)
    .bind(at)
    .bind(&ids.visitor_id)
    .bind(&ids.session_id)
    .bind(&input.name)
    .bind(&clean)
    .bind(parsed.path())
    .bind(referrer)
    .bind(ref_host.as_deref())
    .bind(title)
    .bind(location.country_code.as_deref())
    .bind(location.region.as_deref())
    .bind(location.city.as_deref())
    .bind(location.continent.as_deref())
    .bind(device)
    .bind(&client.browser)
    .bind(client.browser_version.as_deref())
    .bind(&client.os)
    .bind(client.os_version.as_deref())
    .bind(utm_source)
    .bind(utm_medium)
    .bind(utm_campaign)
    .bind(utm_term)
    .bind(utm_content)
    .bind(marketing.revenue_amount.as_deref())
    .bind(marketing.revenue_currency.as_deref())
    .bind(marketing.content_id.as_deref())
    .bind(marketing.content_type.as_deref())
    .bind(marketing.content_author.as_deref())
    .bind(automation.map(|value| value.name.to_owned()).or(hosting))
    .bind(automation.map(|value| value.category))
    .bind(properties)
    .bind(class)
    .bind(privacy_mode)
    .bind(tracker_version.as_deref())
    .bind(bot_reason)
    .bind(&payload)
    .bind(source_id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let Some((event_id, stream_id)) = inserted else {
        return Ok((response_headers, StatusCode::ACCEPTED));
    };
    record_collection_acceptance_by(&state.pool, site, 1, tracker_version.as_deref()).await;
    payload["id"] = json!(event_id);
    state.publish_stream(StreamMessage {
        id: stream_id,
        site_id: site,
        payload,
    });
    Ok((response_headers, StatusCode::ACCEPTED))
}

#[axum::debug_handler]
async fn server_collect(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(batch): Json<ServerEventBatch>,
) -> Result<impl IntoResponse, ApiError> {
    if batch.events.is_empty() || batch.events.len() > 100 {
        return Err(ApiError::BadRequest(
            "events must contain between 1 and 100 items".into(),
        ));
    }
    let key = headers
        .get("x-slimlytics-server-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(ApiError::Unauthorized)?;
    let site: Option<(Uuid, String, Vec<String>)> =
        sqlx::query_as("SELECT id,domain,excluded_paths FROM sites WHERE server_write_key=$1")
            .bind(key)
            .fetch_optional(&state.pool)
            .await?;
    let (site, domain, excluded_paths) = site.ok_or(ApiError::Unauthorized)?;
    let mut excluded = 0_i64;
    if !state.limiter.check(&format!("server:{site}:{}", peer.ip())) {
        record_collection_rejection(&state.pool, site, "server_rate_limited").await;
        return Err(ApiError::RateLimited);
    }

    let total_events = batch.events.len() as i64;
    let site_str = site.to_string();
    let mut occurred_at_v = Vec::with_capacity(batch.events.len());
    let mut visitor_id_v = Vec::with_capacity(batch.events.len());
    let mut session_id_v = Vec::with_capacity(batch.events.len());
    let mut event_name_v = Vec::with_capacity(batch.events.len());
    let mut url_v = Vec::with_capacity(batch.events.len());
    let mut path_v = Vec::with_capacity(batch.events.len());
    let mut referrer_v = Vec::with_capacity(batch.events.len());
    let mut referrer_host_v = Vec::with_capacity(batch.events.len());
    let mut country_code_v = Vec::with_capacity(batch.events.len());
    let mut region_v = Vec::with_capacity(batch.events.len());
    let mut city_v = Vec::with_capacity(batch.events.len());
    let mut continent_code_v = Vec::with_capacity(batch.events.len());
    let mut device_type_v = Vec::with_capacity(batch.events.len());
    let mut browser_v = Vec::with_capacity(batch.events.len());
    let mut browser_version_v = Vec::with_capacity(batch.events.len());
    let mut os_v = Vec::with_capacity(batch.events.len());
    let mut os_version_v = Vec::with_capacity(batch.events.len());
    let mut utm_source_v = Vec::with_capacity(batch.events.len());
    let mut utm_medium_v = Vec::with_capacity(batch.events.len());
    let mut utm_campaign_v = Vec::with_capacity(batch.events.len());
    let mut utm_term_v = Vec::with_capacity(batch.events.len());
    let mut utm_content_v = Vec::with_capacity(batch.events.len());
    let mut automation_name_v = Vec::with_capacity(batch.events.len());
    let mut automation_category_v = Vec::with_capacity(batch.events.len());
    let mut properties_v = Vec::with_capacity(batch.events.len());
    let mut traffic_class_v = Vec::with_capacity(batch.events.len());
    let mut source_event_id_v = Vec::with_capacity(batch.events.len());
    let mut revenue_amount_v = Vec::with_capacity(batch.events.len());
    let mut revenue_currency_v = Vec::with_capacity(batch.events.len());
    let mut content_id_v = Vec::with_capacity(batch.events.len());
    let mut content_type_v = Vec::with_capacity(batch.events.len());
    let mut content_author_v = Vec::with_capacity(batch.events.len());

    for raw in batch.events {
        let event = validate_server_event(raw, &domain)
            .map_err(|message| ApiError::BadRequest(message.into()))?;
        let clean = sanitize_url(event.url.as_str())
            .map_err(|_| ApiError::BadRequest("invalid url".into()))?;
        let referrer = event
            .referrer
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(sanitize_url)
            .transpose()
            .map_err(|_| ApiError::BadRequest("invalid referrer".into()))?;
        let referrer_host = referrer
            .as_deref()
            .and_then(|value| Url::parse(value).ok())
            .and_then(|value| value.host_str().map(str::to_owned));
        // Valid events from excluded pages are acknowledged but never stored.
        if path_excluded(&excluded_paths, event.url.path()) {
            excluded += 1;
            continue;
        }
        let ids = derive_ids(
            &state.identity_secret,
            &site_str,
            &event.client_ip.to_string(),
            &event.user_agent,
            event.occurred_at,
        );
        let (class, automation) = server_event_classification(&event, &state.internal_ips);
        let client = client_metadata(&event.user_agent);
        let location = state
            .geoip
            .as_ref()
            .and_then(|geoip| geoip.lookup(event.client_ip))
            .unwrap_or_default();
        let (mut utm_source, mut utm_medium, mut utm_campaign, mut utm_term, mut utm_content) =
            (None, None, None, None, None);
        for (k, v) in event.url.query_pairs() {
            match k.as_ref() {
                "utm_source" if utm_source.is_none() => utm_source = Some(v.into_owned()),
                "utm_medium" if utm_medium.is_none() => utm_medium = Some(v.into_owned()),
                "utm_campaign" if utm_campaign.is_none() => utm_campaign = Some(v.into_owned()),
                "utm_term" if utm_term.is_none() => utm_term = Some(v.into_owned()),
                "utm_content" if utm_content.is_none() => utm_content = Some(v.into_owned()),
                _ => {}
            }
        }
        let marketing = marketing_context(&event.properties);
        occurred_at_v.push(event.occurred_at);
        visitor_id_v.push(ids.visitor_id);
        session_id_v.push(ids.session_id);
        event_name_v.push(event.event_name);
        url_v.push(clean);
        path_v.push(event.url.path().to_owned());
        referrer_v.push(referrer);
        referrer_host_v.push(referrer_host);
        country_code_v.push(location.country_code);
        region_v.push(location.region);
        city_v.push(location.city);
        continent_code_v.push(location.continent);
        device_type_v.push(client.device_type.to_owned());
        browser_v.push(client.browser);
        browser_version_v.push(client.browser_version);
        os_v.push(client.os);
        os_version_v.push(client.os_version);
        utm_source_v.push(utm_source);
        utm_medium_v.push(utm_medium);
        utm_campaign_v.push(utm_campaign);
        utm_term_v.push(utm_term);
        utm_content_v.push(utm_content);
        automation_name_v.push(automation.map(|v| v.name.to_owned()));
        automation_category_v.push(automation.map(|v| v.category.to_owned()));
        properties_v.push(event.properties);
        traffic_class_v.push(class.to_owned());
        source_event_id_v.push(event.idempotency_key);
        revenue_amount_v.push(marketing.revenue_amount);
        revenue_currency_v.push(marketing.revenue_currency);
        content_id_v.push(marketing.content_id);
        content_type_v.push(marketing.content_type);
        content_author_v.push(marketing.content_author);
    }

    // Take the shared goal advisory lock in its own statement before the bulk insert CTE so
    // that under READ COMMITTED, if we wait on an exclusive goal-creation lock, the CTE gets
    // a fresh snapshot that sees the newly committed goal.
    let mut tx = state.pool.begin().await?;
    lock_site_goals(&mut tx, site, true).await?;
    let accepted: i64 = sqlx::query_scalar(
        "WITH inserted AS (
           INSERT INTO events(
             site_id,occurred_at,visitor_id,session_id,event_name,url,path,referrer,
             referrer_host,country_code,region,city,continent_code,device_type,browser,
             browser_version,os,os_version,utm_source,utm_medium,utm_campaign,utm_term,
             utm_content,automation_name,automation_category,properties,traffic_class,
             source_event_id,revenue_amount,revenue_currency,content_id,content_type,
             content_author,privacy_mode,tracker_version,ingestion_source
           )
           SELECT
             $1,u.occurred_at,u.visitor_id,u.session_id,u.event_name,u.url,u.path,u.referrer,
             u.referrer_host,u.country_code,u.region,u.city,u.continent_code,u.device_type,
             u.browser,u.browser_version,u.os,u.os_version,u.utm_source,u.utm_medium,
             u.utm_campaign,u.utm_term,u.utm_content,u.automation_name,u.automation_category,
             u.properties,u.traffic_class::traffic_class,u.source_event_id,
             u.revenue_amount::numeric,u.revenue_currency,u.content_id,u.content_type,
             u.content_author,'standard','server','server'
           FROM unnest(
               $2::timestamptz[],$3::text[],$4::text[],$5::text[],$6::text[],$7::text[],
               $8::text[],$9::text[],$10::text[],$11::text[],$12::text[],$13::text[],
               $14::text[],$15::text[],$16::text[],$17::text[],$18::text[],$19::text[],
               $20::text[],$21::text[],$22::text[],$23::text[],$24::text[],$25::text[],
               $26::jsonb[],$27::text[],$28::text[],$29::text[],$30::text[],$31::text[],
               $32::text[],$33::text[]
             ) AS u(
               occurred_at,visitor_id,session_id,event_name,url,path,referrer,
               referrer_host,country_code,region,city,continent_code,device_type,browser,
               browser_version,os,os_version,utm_source,utm_medium,utm_campaign,utm_term,
               utm_content,automation_name,automation_category,properties,traffic_class,
               source_event_id,revenue_amount,revenue_currency,content_id,content_type,
               content_author
             )
           ON CONFLICT(site_id,source_event_id) WHERE source_event_id IS NOT NULL
             DO NOTHING
           RETURNING id,visitor_id,occurred_at,event_name,path,traffic_class
         ), _gc AS (
           INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at)
           SELECT g.id,i.id,$1,i.visitor_id,i.occurred_at
           FROM inserted i
           JOIN goals g ON g.site_id=$1 AND g.event_name=i.event_name
             AND (g.path_pattern IS NULL OR i.path LIKE g.path_pattern)
           WHERE i.traffic_class='human'
           ON CONFLICT DO NOTHING
         )
         SELECT count(*)::bigint FROM inserted",
    )
    .bind(site)
    .bind(&occurred_at_v)
    .bind(&visitor_id_v)
    .bind(&session_id_v)
    .bind(&event_name_v)
    .bind(&url_v)
    .bind(&path_v)
    .bind(&referrer_v)
    .bind(&referrer_host_v)
    .bind(&country_code_v)
    .bind(&region_v)
    .bind(&city_v)
    .bind(&continent_code_v)
    .bind(&device_type_v)
    .bind(&browser_v)
    .bind(&browser_version_v)
    .bind(&os_v)
    .bind(&os_version_v)
    .bind(&utm_source_v)
    .bind(&utm_medium_v)
    .bind(&utm_campaign_v)
    .bind(&utm_term_v)
    .bind(&utm_content_v)
    .bind(&automation_name_v)
    .bind(&automation_category_v)
    .bind(&properties_v)
    .bind(&traffic_class_v)
    .bind(&source_event_id_v)
    .bind(&revenue_amount_v)
    .bind(&revenue_currency_v)
    .bind(&content_id_v)
    .bind(&content_type_v)
    .bind(&content_author_v)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let duplicates = total_events - excluded - accepted;
    if accepted > 0 {
        record_collection_acceptance_by(&state.pool, site, accepted, Some("server")).await;
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"accepted":accepted,"duplicates":duplicates,"excluded":excluded})),
    ))
}

async fn record_collection_acceptance_by(
    pool: &PgPool,
    site: Uuid,
    count: i64,
    tracker_version: Option<&str>,
) {
    if let Err(error) = sqlx::query(
        "INSERT INTO collection_health(site_id,accepted_total,last_accepted_at,last_tracker_version) \
         VALUES($1,$3,now(),$2) \
         ON CONFLICT(site_id) DO UPDATE SET \
         accepted_total=collection_health.accepted_total+EXCLUDED.accepted_total, \
         last_accepted_at=now(), \
         last_tracker_version=COALESCE(EXCLUDED.last_tracker_version,collection_health.last_tracker_version), \
         updated_at=now()",
    )
    .bind(site)
    .bind(tracker_version)
    .bind(count)
    .execute(pool)
    .await
    {
        tracing::warn!(%error, %site, "failed to update collection acceptance health");
    }
}

async fn record_collection_rejection(pool: &PgPool, site: Uuid, code: &str) {
    if let Err(error) = sqlx::query(
        "INSERT INTO collection_health(site_id,rejected_total,last_rejected_at,last_rejection_code) \
         VALUES($1,1,now(),$2) \
         ON CONFLICT(site_id) DO UPDATE SET \
         rejected_total=collection_health.rejected_total+1, \
         last_rejected_at=now(), \
         last_rejection_code=EXCLUDED.last_rejection_code, \
         updated_at=now()",
    )
    .bind(site)
    .bind(code)
    .execute(pool)
    .await
    {
        tracing::warn!(%error, %site, "failed to update collection rejection health");
    }
}

async fn collect_options(
    State(state): State<AppState>,
    Path(key): Path<Uuid>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let allowed = state
        .lookup_collect_site(key)
        .await?
        .ok_or(ApiError::NotFound)?
        .allowed_origins;
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Forbidden)?;
    if !origin_allowed(Some(origin), &allowed) {
        return Err(ApiError::Forbidden);
    }
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        origin
            .parse()
            .map_err(|_| ApiError::BadRequest("invalid origin".into()))?,
    );
    response_headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        "POST, OPTIONS".parse().unwrap(),
    );
    response_headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        "content-type".parse().unwrap(),
    );
    response_headers.insert(header::ACCESS_CONTROL_MAX_AGE, "86400".parse().unwrap());
    response_headers.insert(header::VARY, "Origin".parse().unwrap());
    Ok((response_headers, StatusCode::NO_CONTENT))
}

/// Serializes goal creation with ingestion for one site, until the transaction ends.
///
/// Ingestion completes goals that exist when its statement runs, and a new goal backfills
/// events that are committed. Without this lock an event inserted by a transaction that
/// checked goals before the goal was committed, but committed after the backfill read, would
/// be missed by both. Ingestion takes the lock shared; goal creation takes it exclusively, so
/// it waits for in-flight ingestion to commit and later ingestion sees the new goal.
/// Ingestion takes it right after BEGIN, before inserting any event, so lock order is
/// always advisory lock first, then event rows.
async fn lock_site_goals(
    tx: &mut Transaction<'_, Postgres>,
    site: Uuid,
    shared: bool,
) -> Result<(), ApiError> {
    let sql = if shared {
        "SELECT pg_advisory_xact_lock_shared(hashtextextended('slimlytics:goals:' || $1::text, 0))"
    } else {
        "SELECT pg_advisory_xact_lock(hashtextextended('slimlytics:goals:' || $1::text, 0))"
    };
    sqlx::query(sql).bind(site).execute(&mut **tx).await?;
    Ok(())
}

async fn bounds(
    pool: &PgPool,
    site: Uuid,
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
) -> Result<(DateBounds, String), ApiError> {
    let timezone: String = sqlx::query_scalar("SELECT timezone FROM sites WHERE id=$1")
        .bind(site)
        .fetch_one(pool)
        .await?;
    let bounds =
        date_bounds(from, to, &timezone).map_err(|message| ApiError::BadRequest(message.into()))?;
    Ok((bounds, timezone))
}
fn exclusion_patterns(excluded_paths: &[String]) -> Vec<String> {
    // Only '*' is a wildcard in site rules. Escape PostgreSQL LIKE metacharacters first.
    excluded_paths
        .iter()
        .map(|p| {
            p.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
                .replace('*', "%")
        })
        .collect()
}

async fn counts(
    pool: &PgPool,
    site: Uuid,
    a: DateTime<Utc>,
    b: DateTime<Utc>,
    view: TrafficView,
    patterns: &[String],
) -> Result<(i64, i64, i64, i64), ApiError> {
    let sql = view.apply("SELECT count(*) FILTER(WHERE event_name='pageview'),count(DISTINCT visitor_id),count(DISTINCT session_id),count(*) FILTER(WHERE event_name<>'pageview') FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND traffic_class='human' AND path NOT LIKE ALL($4::text[])");
    Ok(sqlx::query_as(&sql)
        .bind(site)
        .bind(a)
        .bind(b)
        .bind(patterns)
        .fetch_one(pool)
        .await?)
}
fn metric(current: i64, previous: i64) -> Metric {
    Metric {
        current,
        previous,
        change_percent: if previous == 0 {
            None
        } else {
            Some((current - previous) as f64 * 100.0 / previous as f64)
        },
    }
}
async fn overview(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Overview>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(overview_data(&s, site, &q, &[]).await?))
}
/// The overview of a site the caller is already authorized for (a member, or a share link
/// resolved to its site), so every surface computes it the same way.
async fn overview_data(
    s: &AppState,
    site: Uuid,
    q: &RangeQuery,
    patterns: &[String],
) -> Result<Overview, ApiError> {
    let ((a, b, _), timezone) = bounds(&s.pool, site, q.from, q.to).await?;
    let (pa, pb, _) = compare_bounds(q.from, q.to, &timezone, q.compare, Utc::now())
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    let view = q.traffic;
    let current_online_sql = view.apply(
        "SELECT count(DISTINCT visitor_id) FROM events \
         WHERE site_id=$1 AND traffic_class='human' \
         AND occurred_at > now() - interval '5 minutes'",
    );
    let session_stats_sql = view.apply(
        "SELECT \
         COALESCE(100.0 * count(*) FILTER (WHERE page_views=1) / NULLIF(count(*),0),0)::float8, \
         COALESCE(avg(duration_seconds),0)::float8 \
         FROM ( \
           SELECT session_id, \
             count(*) FILTER (WHERE event_name='pageview') page_views, \
             EXTRACT(EPOCH FROM max(occurred_at)-min(occurred_at)) duration_seconds \
           FROM events \
           WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND traffic_class='human' \
           AND path NOT LIKE ALL($4::text[]) GROUP BY session_id \
         ) sessions WHERE page_views > 0",
    );
    // Daily rollups hold human counts only; other views group raw events by local day.
    // Site rollups cannot subtract excluded historical paths.
    let use_rollups = view == TrafficView::Human && patterns.is_empty();
    let trend_sql = if use_rollups {
        std::borrow::Cow::Borrowed(
            "SELECT day::date date, \
         COALESCE(r.visitors,live.visitors,0)::bigint visitors, \
         COALESCE(r.page_views,live.page_views,0)::bigint page_views \
         FROM generate_series($2::date,$3::date,interval '1 day') day \
         LEFT JOIN daily_site_rollups r ON r.site_id=$1 AND r.metric_date=day::date \
         LEFT JOIN LATERAL ( \
           SELECT count(DISTINCT visitor_id) visitors, \
             count(*) FILTER(WHERE event_name='pageview') page_views \
           FROM events WHERE r.site_id IS NULL AND site_id=$1 \
             AND traffic_class='human' \
             AND occurred_at >= GREATEST($5, (day::date::timestamp AT TIME ZONE $4)) \
             AND occurred_at < LEAST($6, ((day::date + 1)::timestamp AT TIME ZONE $4)) \
         ) live ON true \
         ORDER BY day",
        )
    } else {
        std::borrow::Cow::Owned(format!(
            "SELECT day::date date, COALESCE(t.visitors,0)::bigint visitors, \
             COALESCE(t.page_views,0)::bigint page_views \
             FROM generate_series($2::date,$3::date,interval '1 day') day \
             LEFT JOIN ( \
               SELECT (occurred_at AT TIME ZONE $4)::date local_day, \
                 count(DISTINCT visitor_id) visitors, \
                 count(*) FILTER(WHERE event_name='pageview') page_views \
               FROM events WHERE site_id=$1 AND occurred_at >= $5 AND occurred_at < $6 \
                 AND {} AND path NOT LIKE ALL($7::text[]) GROUP BY 1 \
             ) t ON t.local_day=day::date \
             ORDER BY day",
            view.predicate()
        ))
    };
    let c_fut = counts(&s.pool, site, a, b, view, patterns);
    let old_fut = counts(&s.pool, site, pa, pb, view, patterns);
    let online_fut = async {
        sqlx::query_scalar::<_, i64>(&current_online_sql)
            .bind(site)
            .fetch_one(&s.pool)
            .await
            .map_err(ApiError::from)
    };
    let session_fut = async {
        sqlx::query_as::<_, (f64, f64)>(&session_stats_sql)
            .bind(site)
            .bind(a)
            .bind(b)
            .bind(patterns)
            .fetch_one(&s.pool)
            .await
            .map_err(ApiError::from)
    };
    let trend_fut = async {
        let mut query = sqlx::query_as::<_, TrendPoint>(&trend_sql)
            .bind(site)
            .bind(q.from)
            .bind(q.to)
            .bind(&timezone)
            .bind(a)
            .bind(b);
        if !use_rollups {
            query = query.bind(patterns);
        }
        query.fetch_all(&s.pool).await.map_err(ApiError::from)
    };
    let hourly_fut = async {
        if q.from == q.to {
            let shift = compare_shift(q.from, q.to, q.compare);
            Ok(Some(
                hourly_trend(&s.pool, site, &timezone, shift, (a, b), view).await?,
            ))
        } else {
            Ok(None)
        }
    };
    let (c, old, current_online, (bounce_rate, avg_duration_seconds), trend, hourly) = tokio::try_join!(
        c_fut,
        old_fut,
        online_fut,
        session_fut,
        trend_fut,
        hourly_fut
    )?;
    Ok(Overview {
        views: metric(c.0, old.0),
        visitors: metric(c.1, old.1),
        sessions: metric(c.2, old.2),
        events: metric(c.3, old.3),
        current_online,
        bounce_rate,
        avg_duration_seconds,
        trend,
        hourly,
    })
}
/// Visitors and page views per hour of a day, beside the hour starting at the same local
/// clock time on its comparison day (see `hour_slots`).
async fn hourly_trend(
    pool: &PgPool,
    site: Uuid,
    timezone: &str,
    shift: chrono::Days,
    (a, b): (DateTime<Utc>, DateTime<Utc>),
    view: TrafficView,
) -> Result<Vec<HourPoint>, ApiError> {
    let slots = hour_slots(timezone, a, b, shift)
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    if slots.is_empty() {
        return Ok(vec![]);
    }
    let hours: Vec<i32> = slots.iter().map(|slot| slot.hour).collect();
    let starts: Vec<_> = slots.iter().map(|slot| slot.start).collect();
    let ends: Vec<_> = slots.iter().map(|slot| slot.end).collect();
    let prior_starts: Vec<_> = slots.iter().map(|slot| slot.prior_start).collect();
    let prior_ends: Vec<_> = slots.iter().map(|slot| slot.prior_end).collect();
    let min_a = *starts.iter().min().unwrap();
    let max_b = *ends.iter().max().unwrap();
    let min_pa = *prior_starts.iter().min().unwrap();
    let max_pb = *prior_ends.iter().max().unwrap();
    let mut points: Vec<HourPoint> = sqlx::query_as(&view.apply(
        "WITH slots AS ( \
           SELECT hour,a,b,pa,pb,n \
           FROM unnest($2::int[],$3::timestamptz[],$4::timestamptz[],$5::timestamptz[],$6::timestamptz[]) \
             WITH ORDINALITY s(hour,a,b,pa,pb,n) \
         ), cur AS ( \
           SELECT s.n, \
             count(DISTINCT e.visitor_id) AS visitors, \
             count(*) FILTER (WHERE e.event_name='pageview') AS page_views \
           FROM slots s \
           JOIN events e ON e.site_id=$1 AND traffic_class='human' \
             AND e.occurred_at >= $7 AND e.occurred_at < $8 \
             AND e.occurred_at >= s.a AND e.occurred_at < s.b \
           GROUP BY s.n \
         ), prev AS ( \
           SELECT s.n, \
             count(DISTINCT e.visitor_id) AS visitors, \
             count(*) FILTER (WHERE e.event_name='pageview') AS page_views \
           FROM slots s \
           JOIN events e ON e.site_id=$1 AND traffic_class='human' \
             AND e.occurred_at >= $9 AND e.occurred_at < $10 \
             AND e.occurred_at >= s.pa AND e.occurred_at < s.pb \
           GROUP BY s.n \
         ) \
         SELECT s.hour, \
           COALESCE(cur.visitors,0)::bigint AS visitors, \
           COALESCE(cur.page_views,0)::bigint AS page_views, \
           COALESCE(prev.visitors,0)::bigint AS previous_visitors, \
           COALESCE(prev.page_views,0)::bigint AS previous_page_views \
         FROM slots s \
         LEFT JOIN cur ON cur.n=s.n \
         LEFT JOIN prev ON prev.n=s.n \
         ORDER BY s.n",
    ))
    .bind(site)
    .bind(&hours)
    .bind(&starts)
    .bind(&ends)
    .bind(&prior_starts)
    .bind(&prior_ends)
    .bind(min_a)
    .bind(max_b)
    .bind(min_pa)
    .bind(max_pb)
    .fetch_all(pool)
    .await?;
    // Hours that have not started yet have no counts of their own.
    let now = Utc::now();
    for (point, start) in points.iter_mut().zip(&starts) {
        if *start > now {
            point.visitors = None;
            point.page_views = None;
        }
    }
    Ok(points)
}
/// How long a previous-period visitor count is reused. Matches the hourly rollup refresh so
/// late-arriving events and retention pruning are picked up on the same cadence.
const PREVIOUS_VISITORS_TTL: Duration = Duration::from_secs(3600);
/// Prune expired previous-period entries once the cache grows past this many.
const PREVIOUS_VISITORS_PRUNE_AT: usize = 4096;

type SummaryRow = (Uuid, i64, i64, i64);
/// A site and its previous period's start and end.
type PreviousPeriodKey = (Uuid, DateTime<Utc>, DateTime<Utc>, TrafficView);
type SessionRow = (Uuid, f64, f64);
type SummaryTrendRow = (Uuid, chrono::NaiveDate, i64, i64);

/// Overview cards for every site the user belongs to, in a handful of set-based queries
/// rather than one overview request (and several raw scans) per site.
async fn site_summaries(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Vec<SiteSummary>>, ApiError> {
    // Range checks do not depend on any site's timezone, so reject bad ranges up front.
    date_bounds(q.from, q.to, "UTC").map_err(|message| ApiError::BadRequest(message.into()))?;
    let sites: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT s.id,s.timezone FROM sites s JOIN site_memberships m ON m.site_id=s.id \
         WHERE m.user_id=$1 ORDER BY s.created_at",
    )
    .bind(u)
    .fetch_all(&s.pool)
    .await?;
    let now = Instant::now();
    let wall_now = Utc::now();
    let view = q.traffic;
    let (mut ids, mut starts, mut ends, mut zones) = (vec![], vec![], vec![], vec![]);
    // Each site's comparison window: where its scan starts, where it ends, and the cache key.
    let (mut prior_starts, mut prior_ends, mut prior_keys) = (vec![], vec![], vec![]);
    let mut cached = std::collections::HashMap::new();
    // A single day is also drawn hour by hour, in each site's own zone (as the overview does).
    let single_day = q.from == q.to;
    let mut day_hours: Vec<Vec<HourSlot>> = vec![];
    for (id, timezone) in sites {
        // Each site's range is its own local calendar days. A site whose timezone cannot place
        // them (an unknown timezone) is left out, so its card alone shows unavailable.
        let Ok((a, b, _)) = date_bounds(q.from, q.to, &timezone) else {
            continue;
        };
        let Ok((pa, pb, _)) = compare_bounds(q.from, q.to, &timezone, q.compare, wall_now) else {
            continue;
        };
        let hours = if single_day {
            // Cards show no comparison day, so no shift: a clock gap on that day cannot matter.
            let Ok(hours) = hour_slots(&timezone, a, b, chrono::Days::new(0)) else {
                continue;
            };
            hours
        } else {
            vec![]
        };
        // Only a period that has fully ended is cached; a future range's "previous" can be live.
        let cacheable = pb <= wall_now;
        let prior_start = match s
            .previous_visitors
            .get(&(id, pa, pb, view))
            .filter(|_| cacheable)
        {
            Some(entry) if now.duration_since(entry.0) < PREVIOUS_VISITORS_TTL => {
                cached.insert(id, entry.1);
                // An empty previous window, so the query skips rescanning that period.
                pb
            }
            _ => pa,
        };
        ids.push(id);
        starts.push(a);
        ends.push(b);
        prior_starts.push(prior_start);
        prior_ends.push(pb);
        prior_keys.push((pa, pb));
        zones.push(timezone);
        day_hours.push(hours);
    }
    if ids.is_empty() {
        return Ok(Json(vec![]));
    }
    // Per-site DISTINCT subqueries hash-aggregate each site separately, several times faster
    // than count(DISTINCT ...) FILTER over every site's rows at once.
    let visitors_sql = view.apply(
        "SELECT r.site_id, \
           (SELECT count(*) FROM (SELECT DISTINCT visitor_id FROM events \
             WHERE site_id=r.site_id AND traffic_class='human' \
             AND occurred_at >= r.a AND occurred_at < r.b) v), \
           (SELECT count(*) FROM (SELECT DISTINCT visitor_id FROM events \
             WHERE site_id=r.site_id AND traffic_class='human' \
             AND occurred_at >= r.pa AND occurred_at < r.pb) v), \
           (SELECT count(*) FROM events WHERE site_id=r.site_id AND traffic_class='human' \
             AND event_name='pageview' AND occurred_at >= r.a AND occurred_at < r.b) \
         FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[],$4::timestamptz[],$5::timestamptz[]) \
           r(site_id,a,b,pa,pb)",
    );
    let visitors = sqlx::query_as::<_, SummaryRow>(&visitors_sql)
        .bind(&ids)
        .bind(&starts)
        .bind(&ends)
        .bind(&prior_starts)
        .bind(&prior_ends)
        .fetch_all(&s.pool);
    let sessions_sql = view.apply(
        "SELECT r.site_id, \
           COALESCE(100.0 * count(*) FILTER (WHERE page_views=1) / NULLIF(count(page_views),0),0)::float8, \
           COALESCE(avg(duration_seconds),0)::float8 \
         FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[]) r(site_id,a,b) \
         LEFT JOIN LATERAL ( \
           SELECT count(*) FILTER (WHERE event_name='pageview') page_views, \
             EXTRACT(EPOCH FROM max(occurred_at)-min(occurred_at)) duration_seconds \
           FROM events WHERE site_id=r.site_id AND traffic_class='human' \
             AND occurred_at >= r.a AND occurred_at < r.b \
           GROUP BY session_id \
         ) sessions ON page_views > 0 \
         GROUP BY r.site_id",
    );
    let sessions = sqlx::query_as::<_, SessionRow>(&sessions_sql)
        .bind(&ids)
        .bind(&starts)
        .bind(&ends)
        .fetch_all(&s.pool);
    // Completed days come from daily_site_rollups; only days without a rollup row (today,
    // or days the hourly refresh has not reached) read raw events. The rollup check sits
    // inside the lateral so PostgreSQL skips the raw scan instead of discarding its result.
    let trend_sql = if view == TrafficView::Human {
        std::borrow::Cow::Borrowed(
            "SELECT r.site_id, day::date, \
           COALESCE(ru.visitors,live.visitors,0)::bigint, \
           COALESCE(ru.page_views,live.page_views,0)::bigint \
         FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[],$4::text[]) r(site_id,a,b,tz) \
         CROSS JOIN generate_series($5::date,$6::date,interval '1 day') day \
         LEFT JOIN daily_site_rollups ru ON ru.site_id=r.site_id AND ru.metric_date=day::date \
         LEFT JOIN LATERAL ( \
           SELECT count(DISTINCT visitor_id) visitors, \
             count(*) FILTER(WHERE event_name='pageview') page_views \
           FROM events WHERE ru.site_id IS NULL AND site_id=r.site_id \
             AND traffic_class='human' \
             AND occurred_at >= GREATEST(r.a, (day::date::timestamp AT TIME ZONE r.tz)) \
             AND occurred_at < LEAST(r.b, ((day::date + 1)::timestamp AT TIME ZONE r.tz)) \
         ) live ON true \
         ORDER BY r.site_id, day",
        )
    } else {
        // Rollups hold human counts only: group each site's raw events by its local day.
        std::borrow::Cow::Owned(format!(
            "SELECT r.site_id, day::date, COALESCE(t.visitors,0)::bigint, \
               COALESCE(t.page_views,0)::bigint \
             FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[],$4::text[]) r(site_id,a,b,tz) \
             CROSS JOIN generate_series($5::date,$6::date,interval '1 day') day \
             LEFT JOIN LATERAL ( \
               SELECT count(DISTINCT visitor_id) visitors, \
                 count(*) FILTER(WHERE event_name='pageview') page_views \
               FROM events WHERE site_id=r.site_id AND {} \
                 AND occurred_at >= GREATEST(r.a, (day::date::timestamp AT TIME ZONE r.tz)) \
                 AND occurred_at < LEAST(r.b, ((day::date + 1)::timestamp AT TIME ZONE r.tz)) \
             ) t ON true \
             ORDER BY r.site_id, day",
            view.predicate()
        ))
    };
    let trend = sqlx::query_as::<_, SummaryTrendRow>(&trend_sql)
        .bind(&ids)
        .bind(&starts)
        .bind(&ends)
        .bind(&zones)
        .bind(q.from)
        .bind(q.to)
        .fetch_all(&s.pool);
    let online_sql = view.apply(
        "SELECT site_id, count(DISTINCT visitor_id) FROM events \
         WHERE site_id=ANY($1) AND traffic_class='human' \
         AND occurred_at > now() - interval '5 minutes' GROUP BY site_id",
    );
    let online = sqlx::query_as::<_, (Uuid, i64)>(&online_sql)
        .bind(&ids)
        .fetch_all(&s.pool);
    // Every site's hours that have started, in one query; later hours stay null.
    let (mut hour_ids, mut hour_starts, mut hour_ends, mut hour_refs) =
        (vec![], vec![], vec![], vec![]);
    for (site_index, (&id, slots)) in ids.iter().zip(&day_hours).enumerate() {
        for (slot_index, slot) in slots.iter().enumerate() {
            if slot.start <= wall_now {
                hour_ids.push(id);
                hour_starts.push(slot.start);
                hour_ends.push(slot.end);
                hour_refs.push((site_index, slot_index));
            }
        }
    }
    let hourly_sql = view.apply(
        "SELECT s.n, \
           (SELECT count(*) FROM (SELECT DISTINCT visitor_id FROM events \
             WHERE site_id=s.site_id AND traffic_class='human' \
             AND occurred_at >= s.a AND occurred_at < s.b) v), \
           (SELECT count(*) FROM events WHERE site_id=s.site_id AND traffic_class='human' \
             AND event_name='pageview' AND occurred_at >= s.a AND occurred_at < s.b) \
         FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[]) \
           WITH ORDINALITY s(site_id,a,b,n)",
    );
    let hourly = async {
        if hour_ids.is_empty() {
            return Ok(vec![]);
        }
        sqlx::query_as::<_, (i64, i64, i64)>(&hourly_sql)
            .bind(&hour_ids)
            .bind(&hour_starts)
            .bind(&hour_ends)
            .fetch_all(&s.pool)
            .await
    };
    // Revenue per currency over the full comparison window (not the visitor cache's
    // shortened one), with a missing currency last.
    let full_prior_starts: Vec<_> = prior_keys.iter().map(|&(pa, _)| pa).collect();
    let revenue_sql = view.apply(
        "SELECT r.site_id, e.revenue_currency::text, \
           COALESCE(sum(e.revenue_amount) FILTER (WHERE e.occurred_at >= r.a AND e.occurred_at < r.b),0)::float8, \
           COALESCE(sum(e.revenue_amount) FILTER (WHERE e.occurred_at >= r.pa AND e.occurred_at < r.pb),0)::float8 \
         FROM unnest($1::uuid[],$2::timestamptz[],$3::timestamptz[],$4::timestamptz[],$5::timestamptz[]) \
           r(site_id,a,b,pa,pb) \
         JOIN events e ON e.site_id=r.site_id AND traffic_class='human' \
           AND e.revenue_amount IS NOT NULL \
           AND ((e.occurred_at >= r.a AND e.occurred_at < r.b) \
             OR (e.occurred_at >= r.pa AND e.occurred_at < r.pb)) \
         GROUP BY r.site_id, e.revenue_currency \
         ORDER BY r.site_id, e.revenue_currency NULLS LAST",
    );
    let revenue = sqlx::query_as::<_, (Uuid, Option<String>, f64, f64)>(&revenue_sql)
        .bind(&ids)
        .bind(&starts)
        .bind(&ends)
        .bind(&full_prior_starts)
        .bind(&prior_ends)
        .fetch_all(&s.pool);
    let (visitors, sessions, trend, online, hourly, revenue) =
        tokio::try_join!(visitors, sessions, trend, online, hourly, revenue)?;
    let mut revenues: std::collections::HashMap<Uuid, Vec<CurrencyRevenue>> =
        std::collections::HashMap::new();
    for (id, currency, current, previous) in revenue {
        revenues.entry(id).or_default().push(CurrencyRevenue {
            currency,
            current,
            previous,
        });
    }

    let mut visitors: std::collections::HashMap<_, _> = visitors
        .into_iter()
        .map(|(id, current, previous, views)| (id, (current, previous, views)))
        .collect();
    let mut sessions: std::collections::HashMap<_, _> = sessions
        .into_iter()
        .map(|(id, bounce, duration)| (id, (bounce, duration)))
        .collect();
    let online: std::collections::HashMap<_, _> = online.into_iter().collect();
    let mut hours: Vec<Option<Vec<HourTotal>>> = day_hours
        .iter()
        .map(|slots| {
            single_day.then(|| {
                slots
                    .iter()
                    .map(|slot| HourTotal {
                        hour: slot.hour,
                        visitors: None,
                        page_views: None,
                    })
                    .collect()
            })
        })
        .collect();
    for (ordinal, visitors, page_views) in hourly {
        let Some(&(site_index, slot_index)) = usize::try_from(ordinal - 1)
            .ok()
            .and_then(|index| hour_refs.get(index))
        else {
            continue;
        };
        if let Some(point) = hours[site_index]
            .as_mut()
            .and_then(|points| points.get_mut(slot_index))
        {
            point.visitors = Some(visitors);
            point.page_views = Some(page_views);
        }
    }
    let mut trends: std::collections::HashMap<Uuid, Vec<TrendPoint>> =
        std::collections::HashMap::new();
    for (id, date, visitors, page_views) in trend {
        trends.entry(id).or_default().push(TrendPoint {
            date,
            visitors,
            page_views,
        });
    }
    if s.previous_visitors.len() >= PREVIOUS_VISITORS_PRUNE_AT {
        s.previous_visitors
            .retain(|_, entry| now.duration_since(entry.0) < PREVIOUS_VISITORS_TTL);
    }
    let summaries = ids
        .iter()
        .zip(&prior_keys)
        .zip(hours)
        .map(|((&id, &(pa, pb)), hourly)| {
            // Raw counts, like the single-site overview, so late events show up immediately.
            let (current, scanned_previous, views) = visitors.remove(&id).unwrap_or_default();
            let previous = match cached.get(&id) {
                Some(&previous) => previous,
                None if pb <= wall_now => {
                    s.previous_visitors
                        .insert((id, pa, pb, view), (now, scanned_previous));
                    scanned_previous
                }
                None => scanned_previous,
            };
            let trend = trends.remove(&id).unwrap_or_default();
            let (bounce_rate, avg_duration_seconds) = sessions.remove(&id).unwrap_or_default();
            SiteSummary {
                site_id: id,
                views,
                visitors: metric(current, previous),
                current_online: online.get(&id).copied().unwrap_or_default(),
                bounce_rate,
                avg_duration_seconds,
                trend,
                hourly,
                revenue: revenues.remove(&id).unwrap_or_default(),
            }
        })
        .collect();
    Ok(Json(summaries))
}
async fn report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, dimension)): Path<(Uuid, String)>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Vec<ReportRow>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(report_rows(&s, site, &dimension, &q, &[]).await?))
}
/// A dimension report for an already-authorized site (see `overview_data`).
async fn report_rows(
    s: &AppState,
    site: Uuid,
    dimension: &str,
    q: &ReportQuery,
    patterns: &[String],
) -> Result<Vec<ReportRow>, ApiError> {
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    if matches!(dimension, "landing-pages" | "exit-pages") {
        let direction = if dimension == "landing-pages" {
            "ASC"
        } else {
            "DESC"
        };
        let sql = format!(
            "WITH ranked AS (
               SELECT path,visitor_id,
                 row_number() OVER(PARTITION BY session_id ORDER BY occurred_at {direction}) rank
               FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
                 AND traffic_class='human' AND event_name='pageview'
             )
             SELECT path value,count(*)::bigint views,count(DISTINCT visitor_id)::bigint visitors
             FROM ranked WHERE rank=1 GROUP BY path ORDER BY views DESC LIMIT $4"
        );
        return Ok(sqlx::query_as(&q.traffic.apply(&sql))
            .bind(site)
            .bind(a)
            .bind(b)
            .bind(limit)
            .fetch_all(&s.pool)
            .await?);
    }
    if dimension == "ai-crawlers" {
        return Ok(sqlx::query_as(
            "SELECT COALESCE(automation_name,'unknown') value,count(*)::bigint views,
                 count(DISTINCT visitor_id)::bigint visitors
                 FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
                   AND automation_category='ai-crawler'
                 GROUP BY 1 ORDER BY views DESC LIMIT $4",
        )
        .bind(site)
        .bind(a)
        .bind(b)
        .bind(limit)
        .fetch_all(&s.pool)
        .await?);
    }
    let column = match dimension {
        "pages" => "path",
        "referrers" => REFERRER_SQL,
        "countries" => "COALESCE(country_code, 'unknown')",
        "regions" => "COALESCE(region, 'unknown')",
        "cities" => "COALESCE(city, 'unknown')",
        "devices" => "COALESCE(device_type, 'unknown')",
        "browsers" => "COALESCE(browser, 'unknown')",
        "operating-systems" => "COALESCE(os, 'unknown')",
        "campaigns" => "COALESCE(utm_campaign, '(none)')",
        "sources" => SOURCE_SQL,
        "mediums" => "COALESCE(utm_medium, '(none)')",
        "content" => "COALESCE(content_id, '(not set)')",
        "content-types" => "COALESCE(content_type, '(not set)')",
        "content-authors" => "COALESCE(content_author, '(not set)')",
        "ai-referrers" => "referrer_host",
        _ => return Err(ApiError::NotFound),
    };
    let extra_filter = if dimension == "ai-referrers" {
        "AND referrer_host IN (
          'chatgpt.com','chat.openai.com','perplexity.ai','claude.ai',
          'copilot.microsoft.com','gemini.google.com'
        )"
    } else {
        ""
    };
    // Page views only, so a report's rows sum to the overview's page views.
    // $5: the site's internal referrer hosts, which referrer and source rows group as (internal).
    let channel = crate::report_query::CHANNEL_SQL;
    let (predicate, value) = match (
        dimension,
        q.focus.as_deref().and_then(|s| s.split_once(':')),
    ) {
        (_, None) if q.focus.is_none() => ("$6::text IS NULL".to_owned(), None),
        ("pages", Some(("page", path))) => (
            format!("coalesce(nullif(rtrim(path,'/'),''),'/')=$6 AND ({channel})='Organic Search'"),
            Some(path),
        ),
        ("devices", Some(("device", device))) => (
            "lower(coalesce(device_type,'unknown'))=$6".to_owned(),
            Some(device),
        ),
        ("referrers", Some(("referrer", host))) => (
            format!(
                "rtrim(lower(referrer_host),'.')=$6 AND ({channel}) NOT IN ('Internal','Direct')"
            ),
            Some(host),
        ),
        ("referrers", Some(("channel", "AI Assistants"))) => {
            (format!("({channel})=$6"), Some("AI Assistants"))
        }
        _ => return Err(ApiError::BadRequest("Invalid report focus".into())),
    };
    let sql=format!("SELECT {column}::text value,count(*) views,count(DISTINCT visitor_id) visitors FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND traffic_class='human' AND event_name='pageview' AND $5::text[] IS NOT NULL {extra_filter} AND ({predicate}) AND path NOT LIKE ALL($7::text[]) GROUP BY 1 ORDER BY views DESC LIMIT $4");
    let internal = internal_referrer_hosts(&s.pool, site).await?;
    Ok(sqlx::query_as(&q.traffic.apply(&sql))
        .bind(site)
        .bind(a)
        .bind(b)
        .bind(limit)
        .bind(&internal)
        .bind(value)
        .bind(patterns)
        .fetch_all(&s.pool)
        .await?)
}

/// Events in a range that bot heuristics removed from visitor reports, by reason. Served by
/// the small `bot_reason IS NOT NULL` partial index, so it is cheap beside the overview.
async fn excluded_traffic(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT bot_reason,count(*)::bigint FROM events
         WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND bot_reason IS NOT NULL
         GROUP BY 1 ORDER BY 2 DESC,1",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .fetch_all(&s.pool)
    .await?;
    let total: i64 = rows.iter().map(|(_, events)| events).sum();
    Ok(Json(json!({
        "total": total,
        "byReason": rows
            .into_iter()
            .map(|(reason, events)| json!({"reason": reason, "events": events}))
            .collect::<Vec<_>>(),
    })))
}

async fn common_journeys(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let rows: Vec<(Vec<String>, i64, i64)> = sqlx::query_as(
        "WITH journeys AS (
           SELECT session_id, visitor_id, array_agg(path ORDER BY occurred_at) steps
           FROM events
           WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
             AND traffic_class='human' AND event_name='pageview'
           GROUP BY session_id,visitor_id
         )
         SELECT steps,count(*)::bigint,count(DISTINCT visitor_id)::bigint
         FROM journeys GROUP BY steps ORDER BY count(*) DESC LIMIT $4",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .bind(q.limit.unwrap_or(50).clamp(1, 200))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| json!({"steps":row.0,"sessions":row.1,"visitors":row.2}))
            .collect(),
    ))
}

async fn attribution(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    type AttributionRow = (String, String, String, i64, i64, f64);
    let rows: Vec<AttributionRow> = sqlx::query_as(
        "WITH first_touch AS (
           SELECT DISTINCT ON(visitor_id) visitor_id,
             COALESCE(utm_source,referrer_host,'(direct)') source,
             COALESCE(utm_medium,'(none)') medium,
             COALESCE(utm_campaign,'(none)') campaign
           FROM events
           WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
             AND traffic_class='human'
           ORDER BY visitor_id,occurred_at
        ), conversions AS (
           SELECT gc.visitor_id,count(DISTINCT gc.id)::bigint conversions
           FROM goal_completions gc JOIN events e ON e.id=gc.event_id
           WHERE gc.site_id=$1 AND gc.occurred_at >= $2 AND gc.occurred_at < $3
             AND e.traffic_class='human' GROUP BY gc.visitor_id
        ), revenue AS (
           SELECT visitor_id,COALESCE(sum(revenue_amount),0)::float8 revenue
           FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
             AND traffic_class='human' GROUP BY visitor_id
         )
         SELECT source,medium,campaign,count(*)::bigint AS visitor_total,
           COALESCE(sum(conversions.conversions),0)::bigint AS conversion_total,
           COALESCE(sum(revenue.revenue),0)::float8 AS revenue_total
         FROM first_touch
         LEFT JOIN conversions USING(visitor_id)
         LEFT JOIN revenue USING(visitor_id)
         GROUP BY source,medium,campaign
         ORDER BY conversion_total DESC,revenue_total DESC,visitor_total DESC LIMIT $4",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                json!({
                    "source":row.0,"medium":row.1,"campaign":row.2,
                    "visitors":row.3,"conversions":row.4,"revenue":row.5
                })
            })
            .collect(),
    ))
}

async fn anomalies(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), timezone) = bounds(&s.pool, site, q.from, q.to).await?;
    let rows: Vec<(chrono::NaiveDate, i64)> = sqlx::query_as(
        "SELECT day::date, COALESCE(r.page_views, live.page_views, 0)::bigint
         FROM generate_series($5::date,$6::date,interval '1 day') day
         LEFT JOIN daily_site_rollups r ON r.site_id=$1 AND r.metric_date=day::date
         LEFT JOIN LATERAL (
           SELECT count(*) AS page_views
           FROM events
           WHERE r.site_id IS NULL AND site_id=$1
             AND traffic_class='human' AND event_name='pageview'
             AND occurred_at >= GREATEST($2, (day::date::timestamp AT TIME ZONE $4))
             AND occurred_at < LEAST($3, ((day::date + 1)::timestamp AT TIME ZONE $4))
         ) live ON true
         ORDER BY day",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .bind(timezone)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?;
    let mut history = Vec::<f64>::new();
    let mut result = Vec::new();
    for (date, views) in rows {
        if history.len() >= 7 {
            let baseline = history[history.len() - 7..].iter().sum::<f64>() / 7.0;
            let deviation = if baseline == 0.0 {
                0.0
            } else {
                (views as f64 - baseline) * 100.0 / baseline
            };
            if deviation.abs() >= 30.0 {
                result.push(json!({
                    "date":date,"metric":"pageViews","value":views,
                    "baseline":baseline,"deviationPercent":deviation,
                    "direction":if deviation > 0.0 {"up"} else {"down"}
                }));
            }
        }
        history.push(views as f64);
    }
    Ok(Json(result))
}

async fn list_annotations(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Vec<Annotation>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(
        sqlx::query_as(
            "SELECT id,site_id,occurred_on,label,created_at FROM annotations
         WHERE site_id=$1 AND occurred_on BETWEEN $2 AND $3 ORDER BY occurred_on DESC",
        )
        .bind(site)
        .bind(q.from)
        .bind(q.to)
        .fetch_all(&s.pool)
        .await?,
    ))
}

fn idempotency_key(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    headers
        .get("idempotency-key")
        .map(|value| {
            value
                .to_str()
                .map_err(|_| ApiError::BadRequest("invalid Idempotency-Key".into()))
                .and_then(|value| {
                    validate_idempotency_key(value)
                        .map_err(|message| ApiError::BadRequest(message.into()))
                })
        })
        .transpose()
}

async fn cached_idempotent_response(
    tx: &mut Transaction<'_, Postgres>,
    user: Uuid,
    site: Uuid,
    operation: &str,
    key: &str,
) -> Result<Option<(StatusCode, Value)>, ApiError> {
    let lock = format!("{user}:{site}:{operation}:{key}");
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(lock)
        .execute(&mut **tx)
        .await?;
    let cached: Option<(i32, Value)> = sqlx::query_as(
        "SELECT response_status,response_body FROM idempotency_keys
         WHERE user_id=$1 AND site_id=$2 AND operation=$3 AND idempotency_key=$4
           AND expires_at>now()",
    )
    .bind(user)
    .bind(site)
    .bind(operation)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;
    cached
        .map(|(status, body)| {
            StatusCode::from_u16(status as u16)
                .map(|status| (status, body))
                .map_err(|_| ApiError::Internal)
        })
        .transpose()
}

async fn save_idempotent_response(
    tx: &mut Transaction<'_, Postgres>,
    identity: (Uuid, Uuid),
    operation: &str,
    key: &str,
    status: StatusCode,
    body: &Value,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO idempotency_keys(
           user_id,site_id,operation,idempotency_key,response_status,response_body
         ) VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(identity.0)
    .bind(identity.1)
    .bind(operation)
    .bind(key)
    .bind(i32::from(status.as_u16()))
    .bind(body)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn create_annotation(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<AnnotationInput>,
) -> Result<Response, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let label = input.label.trim();
    if label.is_empty() || label.len() > 240 {
        return Err(ApiError::BadRequest("invalid annotation label".into()));
    }
    let key = idempotency_key(&headers)?;
    let mut tx = s.pool.begin().await?;
    if let Some(key) = key {
        if let Some((status, body)) =
            cached_idempotent_response(&mut tx, u, site, "create_annotation", key).await?
        {
            tx.commit().await?;
            return Ok((status, Json(body)).into_response());
        }
    }
    let annotation: Annotation = sqlx::query_as(
        "INSERT INTO annotations(site_id,occurred_on,label,created_by)
         VALUES($1,$2,$3,$4)
         RETURNING id,site_id,occurred_on,label,created_at",
    )
    .bind(site)
    .bind(input.occurred_on)
    .bind(label)
    .bind(u)
    .fetch_one(&mut *tx)
    .await?;
    let body = serde_json::to_value(annotation).map_err(|_| ApiError::Internal)?;
    if let Some(key) = key {
        save_idempotent_response(
            &mut tx,
            (u, site),
            "create_annotation",
            key,
            StatusCode::CREATED,
            &body,
        )
        .await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

async fn delete_annotation(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, annotation)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    sqlx::query("DELETE FROM annotations WHERE id=$1 AND site_id=$2")
        .bind(annotation)
        .bind(site)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_funnel(input: &FunnelInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty()
        || input.name.len() > 120
        || !(2..=10).contains(&input.steps.len())
        || input.steps.iter().any(|step| {
            step.label.trim().is_empty()
                || step.label.len() > 120
                || (step.event_name.is_some() == step.path.is_some())
                || step
                    .event_name
                    .as_ref()
                    .or(step.path.as_ref())
                    .is_some_and(|value| value.is_empty() || value.len() > 500)
        })
    {
        return Err(ApiError::BadRequest("invalid funnel".into()));
    }
    Ok(())
}

async fn list_funnels(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    type FunnelRow = (Uuid, String, Value, DateTime<Utc>);
    let rows: Vec<FunnelRow> = sqlx::query_as(
        "SELECT id,name,steps,created_at FROM funnels WHERE site_id=$1 ORDER BY created_at",
    )
    .bind(site)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| json!({"id":row.0,"name":row.1,"steps":row.2,"createdAt":row.3}))
            .collect(),
    ))
}

async fn create_funnel(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<FunnelInput>,
) -> Result<Response, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    validate_funnel(&input)?;
    let key = idempotency_key(&headers)?;
    let mut tx = s.pool.begin().await?;
    if let Some(key) = key {
        if let Some((status, body)) =
            cached_idempotent_response(&mut tx, u, site, "create_funnel", key).await?
        {
            tx.commit().await?;
            return Ok((status, Json(body)).into_response());
        }
    }
    let steps = serde_json::to_value(&input.steps).map_err(|_| ApiError::Internal)?;
    let row: (Uuid, String, Value, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO funnels(site_id,name,steps) VALUES($1,$2,$3)
         RETURNING id,name,steps,created_at",
    )
    .bind(site)
    .bind(input.name.trim())
    .bind(steps)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_conflict)?;
    let body = json!({"id":row.0,"name":row.1,"steps":row.2,"createdAt":row.3});
    if let Some(key) = key {
        save_idempotent_response(
            &mut tx,
            (u, site),
            "create_funnel",
            key,
            StatusCode::CREATED,
            &body,
        )
        .await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

async fn delete_funnel(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, funnel_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    sqlx::query("DELETE FROM funnels WHERE id=$1 AND site_id=$2")
        .bind(funnel_id)
        .bind(site)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn funnel_report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, funnel_id)): Path<(Uuid, Uuid)>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let funnel: Option<(String, Value)> =
        sqlx::query_as("SELECT name,steps FROM funnels WHERE id=$1 AND site_id=$2")
            .bind(funnel_id)
            .bind(site)
            .fetch_optional(&s.pool)
            .await?;
    let (name, steps) = funnel.ok_or(ApiError::NotFound)?;
    let counts: Vec<(i32, i64)> = sqlx::query_as(
        "WITH RECURSIVE step_defs AS (
           SELECT ordinality::int step_index,step
           FROM jsonb_array_elements($4::jsonb) WITH ORDINALITY AS item(step,ordinality)
         ), progress(step_index,visitor_id,matched_at) AS (
           SELECT 1,e.visitor_id,min(e.occurred_at)
           FROM events e JOIN step_defs step ON step.step_index=1
           WHERE e.site_id=$1 AND e.occurred_at >= $2 AND e.occurred_at < $3
             AND e.traffic_class='human' AND (
               (step.step ? 'eventName' AND e.event_name=step.step->>'eventName') OR
               (step.step ? 'path' AND e.path=step.step->>'path')
             )
           GROUP BY e.visitor_id
           UNION ALL
           SELECT step.step_index,progress.visitor_id,next_event.matched_at
           FROM progress
           JOIN step_defs step ON step.step_index=progress.step_index+1
           CROSS JOIN LATERAL (
             SELECT min(e.occurred_at) matched_at FROM events e
             WHERE e.site_id=$1 AND e.visitor_id=progress.visitor_id
               AND e.occurred_at > progress.matched_at AND e.occurred_at < $3
               AND e.traffic_class='human' AND (
                 (step.step ? 'eventName' AND e.event_name=step.step->>'eventName') OR
                 (step.step ? 'path' AND e.path=step.step->>'path')
               )
           ) next_event
           WHERE next_event.matched_at IS NOT NULL
         )
         SELECT step_index,count(DISTINCT visitor_id)::bigint
         FROM progress GROUP BY step_index ORDER BY step_index",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .bind(&steps)
    .fetch_all(&s.pool)
    .await?;
    let step_values = steps.as_array().cloned().unwrap_or_default();
    let first_count = counts.first().map(|row| row.1).unwrap_or(0);
    let report_steps: Vec<Value> = step_values
        .into_iter()
        .enumerate()
        .map(|(index, step)| {
            let visitors = counts
                .iter()
                .find(|row| row.0 == index as i32 + 1)
                .map(|row| row.1)
                .unwrap_or(0);
            json!({
                "index":index+1,
                "label":step.get("label").and_then(Value::as_str).unwrap_or("Step"),
                "visitors":visitors,
                "conversionRate":if first_count == 0 {0.0} else {visitors as f64*100.0/first_count as f64}
            })
        })
        .collect();
    Ok(Json(json!({
        "id":funnel_id,"name":name,"from":q.from,"to":q.to,"steps":report_steps
    })))
}

fn validate_report_subscription(input: &ReportSubscriptionInput) -> Result<(), ApiError> {
    if input.name.trim().is_empty()
        || input.name.trim().len() > 120
        || !matches!(input.frequency.as_str(), "daily" | "weekly")
    {
        return Err(ApiError::BadRequest("invalid report subscription".into()));
    }
    validate_webhook_url(&input.webhook_url)
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    Ok(())
}

async fn list_report_subscriptions(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Vec<ReportSubscription>>, ApiError> {
    require_site(&state.pool, user, site, false).await?;
    Ok(Json(
        sqlx::query_as(
            "SELECT id,site_id,name,webhook_url,frequency,anomaly_only,enabled,next_run_at,
           last_sent_at,last_status,last_error,created_at
         FROM report_subscriptions WHERE site_id=$1 ORDER BY created_at",
        )
        .bind(site)
        .fetch_all(&state.pool)
        .await?,
    ))
}

async fn create_report_subscription(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<ReportSubscriptionInput>,
) -> Result<impl IntoResponse, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    validate_report_subscription(&input)?;
    let subscription: ReportSubscription = sqlx::query_as(
        "INSERT INTO report_subscriptions(
           site_id,created_by,name,webhook_url,frequency,anomaly_only,enabled,next_run_at
         ) VALUES($1,$2,$3,$4,$5,$6,$7,now()+
           CASE $5 WHEN 'daily' THEN interval '1 day' ELSE interval '7 days' END)
         RETURNING id,site_id,name,webhook_url,frequency,anomaly_only,enabled,next_run_at,
           last_sent_at,last_status,last_error,created_at",
    )
    .bind(site)
    .bind(user)
    .bind(input.name.trim())
    .bind(input.webhook_url)
    .bind(input.frequency)
    .bind(input.anomaly_only)
    .bind(input.enabled.unwrap_or(true))
    .fetch_one(&state.pool)
    .await
    .map_err(map_conflict)?;
    let mut body = serde_json::to_value(&subscription).map_err(|_| ApiError::Internal)?;
    body.as_object_mut()
        .expect("subscription is object")
        .insert(
            "signingSecret".into(),
            json!(signing_secret(&state.identity_secret, subscription.id)),
        );
    Ok((StatusCode::CREATED, Json(body)))
}

async fn update_report_subscription(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((site, subscription)): Path<(Uuid, Uuid)>,
    Json(input): Json<ReportSubscriptionInput>,
) -> Result<Json<ReportSubscription>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    validate_report_subscription(&input)?;
    let row: Option<ReportSubscription> = sqlx::query_as(
        "UPDATE report_subscriptions SET name=$3,webhook_url=$4,frequency=$5,
           anomaly_only=$6,enabled=COALESCE($7,enabled),updated_at=now()
         WHERE id=$1 AND site_id=$2
         RETURNING id,site_id,name,webhook_url,frequency,anomaly_only,enabled,next_run_at,
           last_sent_at,last_status,last_error,created_at",
    )
    .bind(subscription)
    .bind(site)
    .bind(input.name.trim())
    .bind(input.webhook_url)
    .bind(input.frequency)
    .bind(input.anomaly_only)
    .bind(input.enabled)
    .fetch_optional(&state.pool)
    .await
    .map_err(map_conflict)?;
    Ok(Json(row.ok_or(ApiError::NotFound)?))
}

async fn delete_report_subscription(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((site, subscription)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let result = sqlx::query("DELETE FROM report_subscriptions WHERE id=$1 AND site_id=$2")
        .bind(subscription)
        .bind(site)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn deliver_report_subscription(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((site, subscription)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM report_subscriptions WHERE id=$1 AND site_id=$2)",
    )
    .bind(subscription)
    .bind(site)
    .fetch_one(&state.pool)
    .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let status = deliver_report(&state.pool, &state.identity_secret, subscription).await?;
    Ok(Json(json!({"status":status})))
}

async fn list_report_deliveries(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path((site, subscription)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<ReportDelivery>>, ApiError> {
    require_site(&state.pool, user, site, false).await?;
    Ok(Json(
        sqlx::query_as(
            "SELECT id,status,response_status,error,created_at FROM report_deliveries
         WHERE site_id=$1 AND subscription_id=$2 ORDER BY created_at DESC LIMIT 50",
        )
        .bind(site)
        .bind(subscription)
        .fetch_all(&state.pool)
        .await?,
    ))
}

fn search_console_config(state: &AppState) -> Result<&SearchConsoleConfig, ApiError> {
    state
        .search_console
        .as_deref()
        .ok_or_else(|| ApiError::BadRequest("Search Console integration is not configured".into()))
}

async fn connect_search_console(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = search_console_config(&s)?;
    let state = oauth_state();
    sqlx::query(
        "INSERT INTO oauth_states(state_hash,user_id,site_id,expires_at)
         VALUES($1,$2,$3,now()+interval '10 minutes')",
    )
    .bind(state_hash(&state))
    .bind(u)
    .bind(site)
    .execute(&s.pool)
    .await?;
    Ok(Json(
        json!({"authorizationUrl":authorization_url(config,&state)}),
    ))
}

#[derive(Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleSitesResponse {
    #[serde(default)]
    site_entry: Vec<GoogleSiteEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleSiteEntry {
    site_url: String,
    #[serde(default)]
    permission_level: String,
}

async fn google_token_request(
    http: &reqwest::Client,
    config: &SearchConsoleConfig,
    parameters: &[(&str, &str)],
) -> Result<GoogleTokenResponse, ApiError> {
    let body = {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        serializer
            .append_pair("client_id", &config.client_id)
            .append_pair("client_secret", &config.client_secret);
        for (key, value) in parameters {
            serializer.append_pair(key, value);
        }
        serializer.finish()
    };
    let response = http
        .post("https://oauth2.googleapis.com/token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Google token request failed");
            ApiError::Internal
        })?;
    if !response.status().is_success() {
        tracing::warn!(status=%response.status(), "Google token request rejected");
        return Err(ApiError::BadRequest(
            "Google authorization could not be completed".into(),
        ));
    }
    response.json().await.map_err(|error| {
        tracing::warn!(%error, "invalid Google token response");
        ApiError::Internal
    })
}

#[axum::debug_handler]
async fn search_console_callback(
    State(s): State<AppState>,
    Query(q): Query<SearchConsoleCallbackQuery>,
) -> Result<Redirect, ApiError> {
    let config = search_console_config(&s)?;
    let state_row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "DELETE FROM oauth_states WHERE state_hash=$1 AND expires_at>now() AND provider='google'
         RETURNING user_id,site_id",
    )
    .bind(state_hash(&q.state))
    .fetch_optional(&s.pool)
    .await?;
    let (user, site) =
        state_row.ok_or_else(|| ApiError::BadRequest("invalid or expired OAuth state".into()))?;
    let tokens = google_token_request(
        &s.http,
        config,
        &[
            ("code", &q.code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", &config.redirect_uri),
        ],
    )
    .await?;
    let missing = missing_scopes(&tokens.scope);
    if !missing.is_empty() {
        tracing::warn!(?missing, "Search Console connect lacks requested scopes");
        return Err(ApiError::BadRequest(
            "Google did not grant every requested permission. Connect Search Console again and allow all permissions so Slimlytics can add and verify properties.".into(),
        ));
    }
    let refresh_token = tokens
        .refresh_token
        .ok_or_else(|| ApiError::BadRequest("Google did not return an offline token".into()))?;
    let sites: GoogleSitesResponse = s
        .http
        .get("https://www.googleapis.com/webmasters/v3/sites")
        .bearer_auth(&tokens.access_token)
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Search Console property request failed");
            ApiError::Internal
        })?
        .error_for_status()
        .map_err(|error| {
            tracing::warn!(%error, "Search Console property request rejected");
            ApiError::BadRequest("Google Search Console access was rejected".into())
        })?
        .json()
        .await
        .map_err(|_| ApiError::Internal)?;
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1")
        .bind(site)
        .fetch_one(&s.pool)
        .await?;
    let property_urls = verified_property_urls(
        sites
            .site_entry
            .into_iter()
            .map(|entry| (entry.site_url, entry.permission_level)),
    );
    let property = preferred_property(&domain, &property_urls);
    let encrypted =
        encrypt_token(&config.encryption_key, &refresh_token).map_err(|_| ApiError::Internal)?;
    let error = property
        .is_none()
        .then(|| "No matching Search Console property was found".to_string());
    sqlx::query(
        "INSERT INTO search_console_integrations(
           site_id,property_url,refresh_token_encrypted,connected_by,last_error
         ) VALUES($1,$2,$3,$4,$5)
         ON CONFLICT(site_id) DO UPDATE SET
           property_url=EXCLUDED.property_url,
           refresh_token_encrypted=EXCLUDED.refresh_token_encrypted,
           connected_by=EXCLUDED.connected_by,last_error=EXCLUDED.last_error,
           -- New credentials have not been synced yet.
           last_synced_at=NULL,
           updated_at=now()",
    )
    .bind(site)
    .bind(property)
    .bind(encrypted)
    .bind(user)
    .bind(error.as_deref())
    .execute(&s.pool)
    .await?;
    let mut return_url = Url::parse(&config.return_uri).map_err(|_| ApiError::Internal)?;
    return_url
        .query_pairs_mut()
        .append_pair(
            "searchConsole",
            if error.is_some() {
                "warning"
            } else {
                "connected"
            },
        )
        .append_pair("site", &site.to_string());
    Ok(Redirect::to(return_url.as_str()))
}

pub async fn refresh_connected_search_console(state: &AppState) -> (usize, usize) {
    if state.search_console.is_none() {
        return (0, 0);
    }
    let (from, to) = refresh_date_range(Utc::now());
    // The stored token ciphertext identifies the connection (each connect re-encrypts it).
    let integrations: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT site_id,connected_by,refresh_token_encrypted
         FROM search_console_integrations WHERE property_url IS NOT NULL",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_else(|error| {
        tracing::error!(%error, "could not list connected Search Console integrations");
        Vec::new()
    });
    let mut succeeded = 0;
    let mut failed = 0;
    for (site, user, connection) in integrations {
        match sync_search_console(
            State(state.clone()),
            CurrentUser(user),
            Path(site),
            Query(RangeQuery {
                from,
                to,
                compare: Default::default(),
                traffic: Default::default(),
            }),
        )
        .await
        {
            Ok(_) => succeeded += 1,
            Err(error) => {
                failed += 1;
                tracing::warn!(%site, %error, "scheduled Search Console refresh failed");
                // A sync that reached Google records its own error; this covers the rest,
                // such as the connecting user losing access to the site.
                // Only for the connection listed above, not one made since.
                if !matches!(error, ApiError::Forbidden | ApiError::NotFound) {
                    continue;
                }
                if let Err(update_error) = sqlx::query(
                    "UPDATE search_console_integrations
                     SET last_error=$2,updated_at=now()
                     WHERE site_id=$1 AND refresh_token_encrypted=$3",
                )
                .bind(site)
                .bind("Scheduled refresh failed; reconnect the integration if this persists")
                .bind(&connection)
                .execute(&state.pool)
                .await
                {
                    tracing::error!(%site, %update_error, "could not persist Search Console refresh failure");
                }
            }
        }
    }
    (succeeded, failed)
}

pub async fn refresh_connected_bing(state: &AppState) -> (usize, usize) {
    if state.bing.is_none() {
        return (0, 0);
    }
    let integrations: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT site_id,connected_by,connection_id
         FROM bing_webmaster_integrations WHERE site_url IS NOT NULL",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_else(|error| {
        tracing::error!(%error, "could not list connected Bing Webmaster integrations");
        Vec::new()
    });
    let mut succeeded = 0;
    let mut failed = 0;
    for (site, user, connection) in integrations {
        match sync_bing(State(state.clone()), CurrentUser(user), Path(site)).await {
            Ok(_) => succeeded += 1,
            Err(error) => {
                failed += 1;
                tracing::warn!(%site, %error, "scheduled Bing Webmaster refresh failed");
                // A claimed sync records its own error against its connection and generation;
                // this covers only a refresh refused before that, when its user lost access
                // (Forbidden) or membership (NotFound).
                if !matches!(error, ApiError::Forbidden | ApiError::NotFound) {
                    continue;
                }
                if let Err(update_error) = sqlx::query(
                    "UPDATE bing_webmaster_integrations
                     SET last_error=$2,updated_at=now() WHERE site_id=$1 AND connection_id=$3",
                )
                .bind(site)
                .bind("Scheduled refresh failed; reconnect the integration if this persists")
                .bind(connection)
                .execute(&state.pool)
                .await
                {
                    tracing::error!(%site, %update_error, "could not persist Bing refresh failure");
                }
            }
        }
    }
    (succeeded, failed)
}

async fn search_console_status(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let configured = s.search_console.is_some();
    type SearchConsoleStatusRow = (Option<String>, Option<DateTime<Utc>>, Option<String>);
    let row: Option<SearchConsoleStatusRow> = sqlx::query_as(
        "SELECT property_url,last_synced_at,last_error
         FROM search_console_integrations WHERE site_id=$1",
    )
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    Ok(Json(match row {
        Some(row) => json!({
            "configured":configured,"connected":true,"propertyUrl":row.0,
            "lastSyncedAt":row.1,"lastError":row.2
        }),
        None => json!({"configured":configured,"connected":false}),
    }))
}

async fn disconnect_search_console(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let mut tx = s.pool.begin().await?;
    // Lock the connection before the metrics, the order a sync takes them, so the two
    // cannot deadlock.
    sqlx::query("SELECT 1 FROM search_console_integrations WHERE site_id=$1 FOR UPDATE")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM search_console_metrics WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM search_console_integrations WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_google_access_token(
    state: &AppState,
    encrypted: &str,
) -> Result<String, ApiError> {
    let config = search_console_config(state)?;
    let refresh = decrypt_token(&config.encryption_key, encrypted).map_err(|error| {
        tracing::error!(error, "stored Search Console token could not be decrypted");
        ApiError::Internal
    })?;
    Ok(google_token_request(
        &state.http,
        config,
        &[("refresh_token", &refresh), ("grant_type", "refresh_token")],
    )
    .await?
    .access_token)
}

/// The site's domain, a fresh Google access token for its Search Console connection, and the
/// stored token ciphertext, which identifies that connection (each connect re-encrypts it).
async fn search_console_access(
    state: &AppState,
    site: Uuid,
) -> Result<(String, String, String), ApiError> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT s.domain,i.refresh_token_encrypted
         FROM search_console_integrations i JOIN sites s ON s.id=i.site_id WHERE i.site_id=$1",
    )
    .bind(site)
    .fetch_optional(&state.pool)
    .await?;
    let (domain, encrypted) =
        row.ok_or_else(|| ApiError::BadRequest("Connect Search Console first".into()))?;
    let access_token = refresh_google_access_token(state, &encrypted).await?;
    Ok((domain, access_token, encrypted))
}

/// Maps a rejected Google API call to a message the user can act on. A 403 can mean a missing
/// grant (e.g. a read-only connection from before Slimlytics added properties) or a disabled API.
async fn google_api_response(
    result: Result<reqwest::Response, reqwest::Error>,
    action: &str,
    rejected: &str,
) -> Result<reqwest::Response, ApiError> {
    let response = result.map_err(|error| {
        tracing::warn!(%error, action, "Google API request failed");
        ApiError::Internal
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    tracing::warn!(%status, action, body, "Google API request rejected");
    Err(ApiError::BadRequest(if status == StatusCode::FORBIDDEN {
        forbidden_message(&body)
    } else {
        rejected.into()
    }))
}

#[derive(Deserialize)]
struct GoogleVerificationToken {
    token: String,
}

#[axum::debug_handler]
async fn add_search_console_property(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let (domain, access_token, connection) = search_console_access(&s, site).await?;
    let property = domain_property(&domain);
    google_api_response(
        s.http
            .put(site_resource_url(&property))
            .bearer_auth(&access_token)
            .header(header::CONTENT_LENGTH, "0")
            .send()
            .await,
        "add property",
        "Google Search Console did not accept the property",
    )
    .await?;
    let verification: GoogleVerificationToken = google_api_response(
        s.http
            .post("https://www.googleapis.com/siteVerification/v1/token")
            .bearer_auth(&access_token)
            .json(&verification_request(&domain))
            .send()
            .await,
        "verification token",
        "Google did not issue a verification token",
    )
    .await?
    .json()
    .await
    .map_err(|_| ApiError::Internal)?;
    sqlx::query(
        "UPDATE search_console_integrations
         SET last_error='Add the DNS TXT record, then verify the property',updated_at=now()
         WHERE site_id=$1 AND property_url IS NULL",
    )
    .bind(site)
    .execute(&s.pool)
    .await?;
    // Publish under the site and connection locks (the order connect, sync, and domain changes
    // use): a disconnect, reconnect, or domain change waits until the record is written, and
    // one that came first means the old account's token must not reach DNS.
    let mut tx = s.pool.begin().await?;
    let current_domain: Option<String> =
        sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR SHARE")
            .bind(site)
            .fetch_optional(&mut *tx)
            .await?;
    let current_connection: Option<String> = sqlx::query_scalar(
        "SELECT refresh_token_encrypted FROM search_console_integrations
         WHERE site_id=$1 FOR UPDATE",
    )
    .bind(site)
    .fetch_optional(&mut *tx)
    .await?;
    if current_domain.as_deref() != Some(domain.as_str())
        || current_connection.as_deref() != Some(connection.as_str())
    {
        return Err(ApiError::BadRequest(
            "Search Console was reconnected or the site changed while adding the property; try again"
                .into(),
        ));
    }
    let automation =
        porkbun_add_record(&s, &mut tx, u, &domain, &domain, "TXT", &verification.token).await?;
    tx.commit().await?;
    Ok(Json(json!({
        "propertyUrl":property,
        "verificationMethod":"DNS_TXT",
        "dnsRecord":{"type":"TXT","name":domain,"value":verification.token},
        "dnsAutomation":automation
    })))
}

#[axum::debug_handler]
async fn verify_search_console_property(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let (domain, access_token, connection) = search_console_access(&s, site).await?;
    let request = verification_request(&domain);
    google_api_response(
        s.http
            .post("https://www.googleapis.com/siteVerification/v1/webResource")
            .query(&[("verificationMethod", "DNS_TXT")])
            .bearer_auth(&access_token)
            .json(&json!({"site":request["site"]}))
            .send()
            .await,
        "verify property",
        "Google could not find the DNS TXT record yet. DNS changes can take a while to appear; try again shortly.",
    )
    .await?;
    let property = domain_property(&domain);
    // Only the connection that was verified may take the property: a disconnect, reconnect, or
    // domain change while Google was checking leaves it untouched.
    let updated = sqlx::query(
        "UPDATE search_console_integrations i
         SET property_url=$2,updated_at=now(),
           -- A different property has not been synced yet; the same one keeps its last
           -- sync's outcome.
           last_error=CASE WHEN i.property_url IS DISTINCT FROM $2
             THEN NULL ELSE i.last_error END,
           last_synced_at=CASE WHEN i.property_url IS DISTINCT FROM $2
             THEN NULL ELSE i.last_synced_at END
         FROM sites s
         WHERE i.site_id=$1 AND s.id=i.site_id AND i.refresh_token_encrypted=$3 AND s.domain=$4",
    )
    .bind(site)
    .bind(&property)
    .bind(&connection)
    .bind(&domain)
    .execute(&s.pool)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::BadRequest(
            "Search Console was reconnected or the site changed during verification; verify again"
                .into(),
        ));
    }
    Ok(Json(json!({"propertyUrl":property,"verified":true})))
}

#[derive(Deserialize)]
struct SearchAnalyticsResponse {
    #[serde(default)]
    rows: Vec<SearchAnalyticsRow>,
}

#[derive(Deserialize)]
struct SearchAnalyticsRow {
    keys: Vec<String>,
    clicks: f64,
    impressions: f64,
    ctr: f64,
    position: f64,
}

#[axum::debug_handler]
async fn sync_search_console(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let _: DateBounds = bounds(&s.pool, site, q.from, q.to).await?.0;
    let integration: Option<(Option<String>, String)> = sqlx::query_as(
        "SELECT property_url,refresh_token_encrypted
         FROM search_console_integrations WHERE site_id=$1",
    )
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    let (property, encrypted) = integration.ok_or(ApiError::NotFound)?;
    let property = property
        .ok_or_else(|| ApiError::BadRequest("No matching Search Console property".into()))?;
    let started = Utc::now();
    let result = fetch_search_console_rows(&s, site, &q, &property, &encrypted).await;
    if let Err(error) = &result {
        // Recorded so reports can say the last sync failed (manual and scheduled alike).
        let message = match error {
            ApiError::BadRequest(message) => message.clone(),
            _ => "Search Console sync failed; try again, and reconnect if this persists".into(),
        };
        // Only for the connection this sync ran on (a reconnect meanwhile re-encrypts the
        // token), and not over a newer sync that has since succeeded.
        sqlx::query(
            "UPDATE search_console_integrations SET last_error=$4,updated_at=now()
             WHERE site_id=$1 AND refresh_token_encrypted=$2 AND property_url=$3
               AND (last_synced_at IS NULL OR last_synced_at < $5)",
        )
        .bind(site)
        .bind(&encrypted)
        .bind(&property)
        .bind(message)
        .bind(started)
        .execute(&s.pool)
        .await?;
    }
    result
}

/// Fetches `q`'s dates from Search Console and replaces the cached rows for them.
async fn fetch_search_console_rows(
    s: &AppState,
    site: Uuid,
    q: &RangeQuery,
    property: &str,
    encrypted: &str,
) -> Result<Json<Value>, ApiError> {
    let access_token = refresh_google_access_token(s, encrypted).await?;
    let url = format!(
        "https://www.googleapis.com/webmasters/v3/sites/{}/searchAnalytics/query",
        url::form_urlencoded::byte_serialize(property.as_bytes()).collect::<String>()
    );
    let mut rows = Vec::new();
    for page in 0..10 {
        let response = s
            .http
            .post(&url)
            .bearer_auth(&access_token)
            .json(&json!({
                "startDate":q.from,"endDate":q.to,
                "dimensions":["date","query","page","country","device"],
                "rowLimit":25000,"startRow":page*25000,
                "dataState":"all"
            }))
            .send()
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Search Console sync request failed");
                ApiError::Internal
            })?
            .error_for_status()
            .map_err(|error| {
                tracing::warn!(%error, "Search Console sync rejected");
                if matches!(
                    error.status(),
                    Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
                ) {
                    return ApiError::BadRequest("Google authorization failed during sync".into());
                }
                ApiError::BadRequest("Search Console sync was rejected".into())
            })?
            .json::<SearchAnalyticsResponse>()
            .await
            .map_err(|_| ApiError::Internal)?;
        let count = response.rows.len();
        rows.extend(response.rows);
        if count < 25_000 {
            break;
        }
    }
    let mut tx = s.pool.begin().await?;
    // Lock the site before the connection, the order site deletion and Bing syncs take them.
    sqlx::query("SELECT 1 FROM sites WHERE id=$1 FOR SHARE")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    // Rows fetched for one connection and property never land on a reconnected one.
    let still_connected: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM search_console_integrations
         WHERE site_id=$1 AND refresh_token_encrypted=$2 AND property_url=$3 FOR UPDATE",
    )
    .bind(site)
    .bind(encrypted)
    .bind(property)
    .fetch_optional(&mut *tx)
    .await?;
    if still_connected.is_none() {
        return Err(ApiError::BadRequest(
            "Search Console was reconnected during sync; sync again".into(),
        ));
    }
    sqlx::query(
        "DELETE FROM search_console_metrics
         WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3",
    )
    .bind(site)
    .bind(q.from)
    .bind(q.to)
    .execute(&mut *tx)
    .await?;
    for row in &rows {
        if row.keys.len() != 5 {
            continue;
        }
        let date = chrono::NaiveDate::parse_from_str(&row.keys[0], "%Y-%m-%d")
            .map_err(|_| ApiError::Internal)?;
        sqlx::query(
            "INSERT INTO search_console_metrics(
               site_id,metric_date,query,page,country,device,clicks,impressions,ctr,position
             ) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             ON CONFLICT(site_id,metric_date,query,page,country,device) DO UPDATE SET
               clicks=EXCLUDED.clicks,impressions=EXCLUDED.impressions,ctr=EXCLUDED.ctr,
               position=EXCLUDED.position,synced_at=now()",
        )
        .bind(site)
        .bind(date)
        .bind(&row.keys[1])
        .bind(&row.keys[2])
        .bind(&row.keys[3])
        .bind(&row.keys[4])
        .bind(row.clicks)
        .bind(row.impressions)
        .bind(row.ctr)
        .bind(row.position)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE search_console_integrations
         SET last_synced_at=now(),last_error=NULL,updated_at=now() WHERE site_id=$1",
    )
    .bind(site)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":"ok","rows":rows.len()})))
}

async fn search_console_report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<SearchConsoleReportQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    if q.to < q.from || (q.to - q.from).num_days() > 366 {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    let dimension = match q.dimension.as_str() {
        "query" => "query",
        "page" => "page",
        "country" => "country",
        "device" => "device",
        "date" => "metric_date::text",
        _ => return Err(ApiError::BadRequest("invalid dimension".into())),
    };
    let sql = format!(
        "SELECT {dimension}::text,sum(clicks)::float8,sum(impressions)::float8,
         CASE WHEN sum(impressions)=0 THEN 0 ELSE sum(clicks)/sum(impressions) END::float8,
         CASE WHEN sum(impressions)=0 THEN 0
              ELSE sum(position*impressions)/sum(impressions) END::float8
         FROM search_console_metrics
         WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3
         GROUP BY 1 ORDER BY sum(clicks) DESC LIMIT $4"
    );
    let rows: Vec<(String, f64, f64, f64, f64)> = sqlx::query_as(&sql)
        .bind(site)
        .bind(q.from)
        .bind(q.to)
        .bind(q.limit.unwrap_or(100).clamp(1, 500))
        .fetch_all(&s.pool)
        .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                json!({"value":row.0,"clicks":row.1,"impressions":row.2,"ctr":row.3,"position":row.4})
            })
            .collect(),
    ))
}

/// Longest current period for SEO opportunities, the same year the other search reports allow.
const SEO_MAX_DAYS: i64 = 366;
type SeoRow = (String, NaiveDate, String, f64, f64, Option<f64>, f64);

/// A cached Search Console page URL with sensitive query parameters redacted, or `None` when it
/// is not a credential-free URL.
fn clean_search_page(page: &str) -> Option<String> {
    let clean = sanitize_url(page).ok()?;
    let url = Url::parse(&clean).ok()?;
    (url.username().is_empty() && url.password().is_none()).then_some(clean)
}

/// Competing pages, weak landing matches, valuable organic landing pages and aggregate
/// correlations for a period, from cached Search Console rows and the site's own sessions.
async fn search_landings_report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(search_landings_value(&s, site, q.from, q.to).await?))
}

async fn search_landings_value(
    s: &AppState,
    site: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Value, ApiError> {
    let q = RangeQuery {
        from,
        to,
        compare: Default::default(),
        traffic: Default::default(),
    };
    if q.to < q.from || (q.to - q.from).num_days() > SEO_MAX_DAYS {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    let (range, _) = bounds(&s.pool, site, q.from, q.to).await?;
    let hosts = internal_referrer_hosts(&s.pool, site).await?;

    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM search_console_integrations
                       WHERE site_id=$1 AND property_url IS NOT NULL)",
    )
    .bind(site)
    .fetch_one(&s.pool)
    .await?;
    let pairs: Vec<(String, String, f64, f64, Option<f64>)> =
        sqlx::query_as(SEARCH_QUERY_PAGES_SQL)
            .bind(site)
            .bind(q.from)
            .bind(q.to)
            .fetch_all(&s.pool)
            .await?;
    let pairs: Vec<QueryPage> = pairs
        .into_iter()
        .filter_map(|(query, page, clicks, impressions, position)| {
            Some(QueryPage {
                query,
                page: clean_search_page(&page)?,
                clicks,
                impressions,
                position,
                ranked_impressions: if position.is_some() { impressions } else { 0.0 },
            })
        })
        .collect();
    let page_daily_clicks: Vec<(String, NaiveDate, f64)> =
        sqlx::query_as(SEARCH_PAGE_DAILY_CLICKS_SQL)
            .bind(site)
            .bind(q.from)
            .bind(q.to)
            .fetch_all(&s.pool)
            .await?;
    let page_daily_clicks: Vec<_> = page_daily_clicks
        .into_iter()
        .filter_map(|(page, date, clicks)| Some((clean_search_page(&page)?, date, clicks)))
        .collect();
    let covered: BTreeSet<NaiveDate> = sqlx::query_scalar(
        "SELECT DISTINCT metric_date FROM search_console_metrics
         WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3",
    )
    .bind(site)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?
    .into_iter()
    .collect();

    let landings: Vec<(String, f64, f64)> = sqlx::query_as(ORGANIC_LANDINGS_SQL)
        .bind(site)
        .bind(range.0)
        .bind(range.1)
        .bind(&hosts)
        .fetch_all(&s.pool)
        .await?;
    let landings: Vec<OrganicLanding> = landings
        .into_iter()
        .map(|(path, sessions, converting_sessions)| OrganicLanding {
            path,
            sessions,
            converting_sessions,
        })
        .collect();
    // Google reports Pacific calendar dates, independent of the site's attribution range.
    const SEARCH_ZONE: &str = "America/Los_Angeles";
    let search_range = date_bounds(q.from, q.to, SEARCH_ZONE)
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    let daily_conversions: std::collections::BTreeMap<NaiveDate, f64> =
        sqlx::query_as::<_, (NaiveDate, f64)>(DAILY_CONVERSIONS_SQL)
            .bind(site)
            .bind(search_range.0)
            .bind(search_range.1)
            .bind(SEARCH_ZONE)
            .fetch_all(&s.pool)
            .await?
            .into_iter()
            .collect();

    Ok(search_landings(
        &LandingInputs {
            connected,
            pairs: &pairs,
            landings: &landings,
            page_daily_clicks: &page_daily_clicks,
            daily_conversions: &daily_conversions,
            covered: &covered,
        },
        q.from,
        q.to,
        &LandingThresholds::default(),
    ))
}

/// SEO quick wins, rising queries, sustained decay and inactive pages from the cached Search
/// Console and Bing rows, per engine, with coverage for the period and its matched predecessor.
async fn seo_opportunities_report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(seo_opportunities_value(&s, site, q.from, q.to).await?))
}

async fn seo_opportunities_value(
    s: &AppState,
    site: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Value, ApiError> {
    let q = RangeQuery {
        from,
        to,
        compare: Default::default(),
        traffic: Default::default(),
    };
    if q.to < q.from || (q.to - q.from).num_days() > SEO_MAX_DAYS {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    if q.from
        .checked_sub_signed(ChronoDuration::days((q.to - q.from).num_days() + 1))
        .is_none()
    {
        return Err(ApiError::BadRequest("invalid comparison range".into()));
    }
    let (previous_from, previous_to) = previous_period(q.from, q.to);
    let thresholds = SeoThresholds::default();

    let google_connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM search_console_integrations
                       WHERE site_id=$1 AND property_url IS NOT NULL)",
    )
    .bind(site)
    .fetch_one(&s.pool)
    .await?;
    // Search Console rows are per query, page, country and device; fold them to one row per day
    // for each query and each page, position weighted by impressions.
    let google_rows: Vec<SeoRow> = sqlx::query_as(
        "SELECT kind, metric_date, value, sum(clicks)::float8, sum(impressions)::float8,
                    (sum(position*impressions)/NULLIF(sum(impressions),0))::float8,
                    sum(impressions)::float8
             FROM search_console_metrics,
                  LATERAL (VALUES ('query', query), ('page', page)) AS v(kind, value)
             WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3 AND value<>''
             GROUP BY kind, metric_date, value",
    )
    .bind(site)
    .bind(previous_from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?;
    let google_days: BTreeSet<NaiveDate> = sqlx::query_scalar(
        "SELECT DISTINCT metric_date FROM search_console_metrics
         WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3",
    )
    .bind(site)
    .bind(previous_from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?
    .into_iter()
    .collect();

    let bing_connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM bing_webmaster_integrations
                       WHERE site_id=$1 AND site_url IS NOT NULL)",
    )
    .bind(site)
    .fetch_one(&s.pool)
    .await?;
    let bing_rows: Vec<SeoRow> = sqlx::query_as(
        "SELECT kind, metric_date, value, clicks, impressions, position, ranked_impressions
         FROM bing_webmaster_metrics
         WHERE site_id=$1 AND kind IN ('query','page') AND metric_date BETWEEN $2 AND $3",
    )
    .bind(site)
    .bind(previous_from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?;
    // Bing's query and page rows come in multi-day buckets; its daily site totals say which days
    // were actually synced.
    let bing_days: BTreeSet<NaiveDate> = sqlx::query_scalar(
        "SELECT metric_date FROM bing_webmaster_metrics
         WHERE site_id=$1 AND kind='total' AND metric_date BETWEEN $2 AND $3",
    )
    .bind(site)
    .bind(previous_from)
    .bind(q.to)
    .fetch_all(&s.pool)
    .await?
    .into_iter()
    .collect();

    let metrics = |rows: Vec<SeoRow>| {
        rows.into_iter()
            .filter_map(
                |(kind, date, value, clicks, impressions, position, ranked_impressions)| {
                    let value = if kind == "page" {
                        let clean = sanitize_url(&value).ok()?;
                        let url = Url::parse(&clean).ok()?;
                        if !url.username().is_empty() || url.password().is_some() {
                            return None;
                        }
                        clean
                    } else {
                        value
                    };
                    Some(SeoMetric {
                        kind: if kind == "page" {
                            SeoKind::Page
                        } else {
                            SeoKind::Query
                        },
                        date,
                        value,
                        clicks,
                        impressions,
                        position,
                        ranked_impressions,
                    })
                },
            )
            .collect::<Vec<_>>()
    };
    Ok(json!({
        "from": q.from,
        "to": q.to,
        "previousFrom": previous_from,
        "previousTo": previous_to,
        "thresholds": thresholds,
        "sources": [
            seo_opportunities(SeoSource::Google, google_connected, &metrics(google_rows),
                              &google_days, q.from, q.to, &thresholds),
            seo_opportunities(SeoSource::Bing, bing_connected, &metrics(bing_rows),
                              &bing_days, q.from, q.to, &thresholds),
        ],
    }))
}

fn porkbun_config(state: &AppState) -> Result<&PorkbunConfig, ApiError> {
    state.porkbun.as_deref().ok_or_else(|| {
        ApiError::BadRequest("Porkbun DNS automation is not configured on this deployment".into())
    })
}

/// A Porkbun API call's outcome: the parsed body on success, or Porkbun's error code and a
/// message safe to show (both keys redacted). Response bodies are never logged.
async fn porkbun_call(
    state: &AppState,
    config: &PorkbunConfig,
    path: &str,
    keys: (&str, &str),
    mut body: Value,
) -> Result<Value, (String, String)> {
    body["apikey"] = json!(keys.0);
    body["secretapikey"] = json!(keys.1);
    let response = state
        .http
        .post(format!("{}/{path}", config.api_base.trim_end_matches('/')))
        .json(&body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(error = %error.without_url(), path, "Porkbun request failed");
            (
                "UNREACHABLE".to_string(),
                "Porkbun could not be reached".to_string(),
            )
        })?;
    let status = response.status();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() && value["status"] == "SUCCESS" {
        return Ok(value);
    }
    let code = value["code"].as_str().unwrap_or("ERROR").to_string();
    tracing::warn!(%status, path, code, "Porkbun request rejected");
    let message = value["message"]
        .as_str()
        .unwrap_or("Porkbun rejected the request")
        .replace(keys.0, "[redacted]")
        .replace(keys.1, "[redacted]");
    Err((code, message))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PorkbunKeysInput {
    api_key: String,
    secret_api_key: String,
}

async fn porkbun_status(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<Json<Value>, ApiError> {
    let hint: Option<String> =
        sqlx::query_scalar("SELECT api_key_hint FROM porkbun_credentials WHERE user_id=$1")
            .bind(u)
            .fetch_optional(&s.pool)
            .await?;
    Ok(Json(json!({
        "configured":s.porkbun.is_some(),"connected":hint.is_some(),"apiKeyHint":hint
    })))
}

/// Checks the keys with Porkbun's ping and stores them encrypted for this user.
async fn save_porkbun(
    State(s): State<AppState>,
    SessionUser(u): SessionUser,
    Json(input): Json<PorkbunKeysInput>,
) -> Result<Json<Value>, ApiError> {
    let config = porkbun_config(&s)?;
    let (api_key, secret) = (input.api_key.trim(), input.secret_api_key.trim());
    if api_key.is_empty() || secret.is_empty() || api_key.len() > 200 || secret.len() > 200 {
        return Err(ApiError::BadRequest(
            "Enter your Porkbun API key and secret key".into(),
        ));
    }
    porkbun_call(&s, config, "ping", (api_key, secret), json!({}))
        .await
        .map_err(|(_, message)| ApiError::BadRequest(format!("Porkbun: {message}")))?;
    let encrypt =
        |value: &str| encrypt_token(&config.encryption_key, value).map_err(|_| ApiError::Internal);
    let hint = key_hint(api_key);
    sqlx::query(
        "INSERT INTO porkbun_credentials(user_id,api_key_encrypted,secret_key_encrypted,api_key_hint)
         VALUES($1,$2,$3,$4)
         ON CONFLICT(user_id) DO UPDATE SET api_key_encrypted=EXCLUDED.api_key_encrypted,
           secret_key_encrypted=EXCLUDED.secret_key_encrypted,
           api_key_hint=EXCLUDED.api_key_hint,updated_at=now()",
    )
    .bind(u)
    .bind(encrypt(api_key)?)
    .bind(encrypt(secret)?)
    .bind(&hint)
    .execute(&s.pool)
    .await?;
    Ok(Json(
        json!({"configured":true,"connected":true,"apiKeyHint":hint}),
    ))
}

async fn delete_porkbun(
    State(s): State<AppState>,
    SessionUser(u): SessionUser,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM porkbun_credentials WHERE user_id=$1")
        .bind(u)
        .execute(&s.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Creates a verification record with the requesting user's Porkbun keys, in the longest zone of
/// theirs that holds `fqdn`. Returns `None` when the user has not connected Porkbun, else
/// `{provider, status: created|exists|failed, message?}`. Never fails the caller: a failure is
/// reported so the user can add the record by hand.
async fn porkbun_add_record(
    state: &AppState,
    // The caller's transaction, which holds the site and connection locks: the keys are read
    // (and share-locked) on it, so disconnecting or replacing them waits for this write, and
    // no second pooled connection is needed while those locks are held.
    conn: &mut sqlx::PgConnection,
    user: Uuid,
    site_domain: &str,
    fqdn: &str,
    record_type: &str,
    content: &str,
) -> Result<Option<Value>, ApiError> {
    let Some(config) = state.porkbun.as_deref() else {
        return Ok(None);
    };
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT api_key_encrypted,secret_key_encrypted FROM porkbun_credentials
         WHERE user_id=$1 FOR SHARE",
    )
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((key, secret)) = row else {
        return Ok(None);
    };
    let failed = |message: String| {
        Ok(Some(
            json!({"provider":"porkbun","status":"failed","message":message}),
        ))
    };
    // Unreadable keys (e.g. a rotated integration key) must not cost the user the manual record.
    let (key, secret) = match (
        decrypt_token(&config.encryption_key, &key),
        decrypt_token(&config.encryption_key, &secret),
    ) {
        (Ok(key), Ok(secret)) => (key, secret),
        _ => {
            tracing::error!("stored Porkbun keys could not be decrypted");
            return failed(
                "Your saved Porkbun keys can't be read. Enter them again in your account.".into(),
            );
        }
    };
    let keys = (key.as_str(), secret.as_str());
    // The zone is the longest of the site domain's parents that this Porkbun account holds; a
    // record name never sits above the site's own domain. The account is listed once, page by
    // page (Porkbun returns up to 1000 domains per page).
    let mut held = std::collections::HashSet::new();
    let mut start = 0_usize;
    loop {
        let page = match porkbun_call(
            state,
            config,
            "domain/listAll",
            keys,
            json!({"start":start}),
        )
        .await
        {
            Ok(value) => value["domains"].as_array().cloned().unwrap_or_default(),
            Err((_, message)) => return failed(message),
        };
        held.extend(
            page.iter()
                .filter_map(|entry| entry["domain"].as_str())
                .map(str::to_ascii_lowercase),
        );
        // A short page is the last; the cap bounds a misbehaving API.
        if page.len() < 1000 || start >= 50_000 {
            break;
        }
        start += page.len();
    }
    let zone = zone_candidates(site_domain)
        .into_iter()
        .find(|candidate| held.contains(candidate));
    let Some(zone) = zone else {
        return failed(format!("{site_domain} is not in your Porkbun account"));
    };
    // A record in Porkbun's zone is only public if Porkbun serves the domain's DNS; if that
    // can't be confirmed, nothing is created and the user gets the manual record.
    let servers: Vec<String> = match porkbun_call(
        state,
        config,
        &format!("domain/getNs/{zone}"),
        keys,
        json!({}),
    )
    .await
    {
        Ok(value) => value["ns"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(|ns| ns.trim_end_matches('.').to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default(),
        Err((_, message)) => {
            return failed(format!(
                "Couldn't check which DNS provider serves {zone}: {message}"
            ))
        }
    };
    if servers.is_empty() {
        return failed(format!("Couldn't check which DNS provider serves {zone}"));
    }
    if !servers.iter().all(|ns| ns.ends_with(".porkbun.com")) {
        return failed(format!(
            "{zone} uses nameservers outside Porkbun ({}), so add the record with that DNS provider",
            servers.join(", ")
        ));
    }
    let Some(name) = relative_name(fqdn, &zone) else {
        return failed(format!("{fqdn} is outside {zone}"));
    };
    // A subdomain delegated elsewhere (NS records in this zone at or above the record name)
    // is answered by that other provider, so a record written here would never be seen.
    let labels: Vec<&str> = name.split('.').filter(|label| !label.is_empty()).collect();
    for start in 0..labels.len() {
        let delegated_name = labels[start..].join(".");
        match porkbun_call(
            state,
            config,
            &format!("dns/retrieveByNameType/{zone}/NS/{delegated_name}"),
            keys,
            json!({}),
        )
        .await
        {
            Ok(value)
                if value["records"]
                    .as_array()
                    .is_some_and(|list| !list.is_empty()) =>
            {
                return failed(format!(
                    "{delegated_name}.{zone} is delegated to other nameservers, so add the record with that DNS provider"
                ));
            }
            Ok(_) => {}
            Err((_, message)) => {
                return failed(format!(
                    "Couldn't check DNS delegation in {zone}: {message}"
                ))
            }
        }
    }
    // Look before creating, so a record already in place counts as done.
    let records = match porkbun_call(
        state,
        config,
        &format!("dns/retrieveByNameType/{zone}/{record_type}/{name}"),
        keys,
        json!({}),
    )
    .await
    {
        Ok(value) => value["records"].as_array().cloned().unwrap_or_default(),
        Err((code, message)) => {
            return failed(if code == "API_ACCESS_DISABLED" {
                format!("API access is off for {zone} in Porkbun. Turn it on in Porkbun's domain management, then try again.")
            } else {
                message
            })
        }
    };
    let same = |record: &Value| {
        record["content"]
            .as_str()
            // TXT values may come back quoted and are case-sensitive (Google's tokens are);
            // CNAME targets are host names, compared without case or a trailing dot.
            .is_some_and(|value| {
                if record_type == "TXT" {
                    value.trim_matches('"') == content
                } else {
                    value.trim_end_matches('.').eq_ignore_ascii_case(content)
                }
            })
    };
    if records.iter().any(same) {
        return Ok(Some(
            json!({"provider":"porkbun","status":"exists","zone":zone}),
        ));
    }
    match porkbun_call(
        state,
        config,
        &format!("dns/create/{zone}"),
        keys,
        json!({"name":name,"type":record_type,"content":content,"ttl":600}),
    )
    .await
    {
        Ok(_) => Ok(Some(
            json!({"provider":"porkbun","status":"created","zone":zone}),
        )),
        Err((code, _)) if code == "DUPLICATE_RECORD" => Ok(Some(
            json!({"provider":"porkbun","status":"exists","zone":zone}),
        )),
        Err((code, message)) => failed(if code == "API_ACCESS_DISABLED" {
            format!("API access is off for {zone} in Porkbun. Turn it on in Porkbun's domain management, then try again.")
        } else {
            message
        }),
    }
}

fn bing_config(state: &AppState) -> Result<&BingConfig, ApiError> {
    state.bing.as_deref().ok_or_else(|| {
        ApiError::BadRequest("Bing Webmaster Tools integration is not configured".into())
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BingConnectRequest {
    api_key: String,
}

#[derive(Deserialize)]
struct BingResponse<T> {
    // Required: a success without `d` is malformed and must not wipe the cache as "no data".
    // (AddSite answers `{"d":null}`, which a `Value` accepts.)
    d: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BingSite {
    url: String,
    #[serde(default)]
    is_verified: bool,
    #[serde(default)]
    authentication_code: Option<String>,
    #[serde(default)]
    dns_verification_code: Option<String>,
}

/// A row of GetQueryStats or GetPageStats; for pages, `query` holds the page URL.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BingStatsRow {
    query: String,
    date: String,
    clicks: f64,
    impressions: f64,
    #[serde(default)]
    avg_impression_position: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BingTrafficRow {
    date: String,
    clicks: f64,
    impressions: f64,
}

/// Calls a Bing Webmaster API method, turning a rejection into a message the user can act on.
/// With a `body` the call is a JSON POST; otherwise a GET with the site as a query parameter.
async fn bing_request<T: serde::de::DeserializeOwned>(
    state: &AppState,
    config: &BingConfig,
    method: &str,
    credential: &BingCredential<'_>,
    site_url: Option<&str>,
    body: Option<Value>,
) -> Result<T, ApiError> {
    let url = match credential {
        BingCredential::ApiKey(key) => api_url(&config.api_base, method, key, site_url),
        BingCredential::Bearer(_) => method_url(&config.api_base, method, site_url).into(),
    };
    let mut request = match &body {
        Some(body) => state.http.post(url).json(body),
        None => state.http.get(url),
    };
    if let BingCredential::Bearer(token) = credential {
        request = request.bearer_auth(token);
    }
    let response = request
        // Bound how long connect and sync can hang (and keep the site's controls disabled).
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| {
            // The URL may carry the API key, so it must never reach the logs.
            let error = error.without_url();
            tracing::warn!(%error, method, "Bing Webmaster request failed");
            ApiError::Internal
        })?;
    let status = response.status();
    if !status.is_success() {
        // The raw body may echo the request URL and its key in any encoding, so it is never
        // logged; only Bing's decoded message, redacted, is logged and shown.
        let body = response.text().await.unwrap_or_default();
        let message = bing_error_message(&body, credential.secret());
        tracing::warn!(%status, method, message, "Bing Webmaster request rejected");
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(ApiError::BadRequest("Bing authorization failed".into()));
        }
        return Err(ApiError::BadRequest(match message {
            Some(message) => format!("Bing Webmaster Tools rejected the request: {message}"),
            None => "Bing Webmaster Tools rejected the request. Check the connection.".into(),
        }));
    }
    Ok(response
        .json::<BingResponse<T>>()
        .await
        .map_err(|error| {
            let error = error.without_url();
            tracing::warn!(%error, method, "invalid Bing Webmaster response");
            ApiError::Internal
        })?
        .d)
}

#[derive(Deserialize)]
struct BingTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

/// Calls Bing's OAuth token endpoint (authorization code or refresh token grant).
async fn bing_token_request(
    state: &AppState,
    oauth: &BingOAuthConfig,
    parameters: &[(&str, &str)],
) -> Result<BingTokenResponse, ApiError> {
    let mut form = vec![
        ("client_id", oauth.client_id.as_str()),
        ("client_secret", oauth.client_secret.as_str()),
    ];
    form.extend_from_slice(parameters);
    let response = state
        .http
        .post(bing_token_url(oauth))
        .form(&form)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(error = %error.without_url(), "Bing token request failed");
            ApiError::Internal
        })?;
    if !response.status().is_success() {
        // The body is not logged: it could echo the code or tokens.
        tracing::warn!(status = %response.status(), "Bing token request rejected");
        return Err(ApiError::BadRequest(
            "Bing did not accept the sign-in. Connect Bing Webmaster Tools again.".into(),
        ));
    }
    response.json().await.map_err(|_| {
        tracing::warn!("invalid Bing token response");
        ApiError::Internal
    })
}

/// A Bing connection, ready to make API calls.
struct BingConnection {
    connection_id: Uuid,
    site_url: Option<String>,
    domain: String,
    oauth: bool,
    /// The API key, or a fresh OAuth access token.
    secret: String,
}

impl BingConnection {
    fn credential(&self) -> BingCredential<'_> {
        if self.oauth {
            BingCredential::Bearer(&self.secret)
        } else {
            BingCredential::ApiKey(&self.secret)
        }
    }
}

/// Exchanges a connection's stored refresh token for an access token, saving a rotated refresh
/// token in the same transaction.
async fn refresh_bing_token(
    state: AppState,
    encryption_key: [u8; 32],
    client: BingOAuthConfig,
    site: Uuid,
    connection_id: Uuid,
) -> Result<String, ApiError> {
    // One refresh at a time per site: if Bing rotates refresh tokens, a concurrent exchange of
    // the same token could invalidate the other or save an older token over a newer one. The
    // token is re-read under the lock, so a waiting refresh uses the one just saved.
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('bing-refresh:' || $1::uuid::text, 0))",
    )
    .bind(site)
    .execute(&mut *tx)
    .await?;
    let current: Option<String> = sqlx::query_scalar(
        "SELECT api_key_encrypted FROM bing_webmaster_integrations
         WHERE site_id=$1 AND connection_id=$2",
    )
    .bind(site)
    .bind(connection_id)
    .fetch_optional(&mut *tx)
    .await?;
    let current = current.ok_or_else(|| {
        ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected or disconnected; try again".into(),
        )
    })?;
    let refresh = decrypt_token(&encryption_key, &current).map_err(|error| {
        tracing::error!(
            error,
            "stored Bing Webmaster credential could not be decrypted"
        );
        ApiError::Internal
    })?;
    let tokens = bing_token_request(
        &state,
        &client,
        &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
    )
    .await?;
    if let Some(rotated) = tokens.refresh_token.filter(|token| *token != refresh) {
        let encrypted = encrypt_token(&encryption_key, &rotated).map_err(|_| ApiError::Internal)?;
        sqlx::query(
            "UPDATE bing_webmaster_integrations SET api_key_encrypted=$3,updated_at=now()
             WHERE site_id=$1 AND connection_id=$2",
        )
        .bind(site)
        .bind(connection_id)
        .bind(encrypted)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(tokens.access_token)
}

/// Loads a site's Bing connection, decrypting the API key or exchanging the stored refresh token
/// for an access token (saving a rotated refresh token for this same connection).
async fn bing_connection(
    state: &AppState,
    config: &BingConfig,
    site: Uuid,
) -> Result<BingConnection, ApiError> {
    let row: Option<(Uuid, Option<String>, String, String, String)> = sqlx::query_as(
        "SELECT i.connection_id,i.site_url,s.domain,i.auth_kind,i.api_key_encrypted
         FROM bing_webmaster_integrations i JOIN sites s ON s.id=i.site_id WHERE i.site_id=$1",
    )
    .bind(site)
    .fetch_optional(&state.pool)
    .await?;
    let (connection_id, site_url, domain, auth_kind, encrypted) =
        row.ok_or_else(|| ApiError::BadRequest("Connect Bing Webmaster Tools first".into()))?;
    let stored = decrypt_token(&config.encryption_key, &encrypted).map_err(|error| {
        tracing::error!(
            error,
            "stored Bing Webmaster credential could not be decrypted"
        );
        ApiError::Internal
    })?;
    let oauth = auth_kind == "oauth";
    let secret = if oauth {
        let client = config.oauth.as_ref().ok_or_else(|| {
            ApiError::BadRequest(
                "Bing sign-in is no longer configured on this deployment; connect with an API key"
                    .into(),
            )
        })?;
        // Spawned, so a client that disconnects mid-refresh cannot cancel it between Bing
        // rotating the refresh token and Slimlytics saving the new one.
        tokio::spawn(refresh_bing_token(
            state.clone(),
            config.encryption_key,
            client.clone(),
            site,
            connection_id,
        ))
        .await
        .map_err(|error| {
            tracing::error!(%error, "Bing token refresh task failed");
            ApiError::Internal
        })??
    } else {
        stored
    };
    Ok(BingConnection {
        connection_id,
        site_url,
        domain,
        oauth,
        secret,
    })
}

async fn bing_status(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let configured = s.bing.is_some();
    let oauth = s.bing.as_ref().is_some_and(|config| config.oauth.is_some());
    type BingStatusRow = (
        Option<String>,
        Option<DateTime<Utc>>,
        Option<String>,
        String,
    );
    let row: Option<BingStatusRow> = sqlx::query_as(
        "SELECT site_url,last_synced_at,last_error,auth_kind
         FROM bing_webmaster_integrations WHERE site_id=$1",
    )
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    Ok(Json(match row {
        Some(row) => json!({
            "configured":configured,"oauthConfigured":oauth,"connected":true,"siteUrl":row.0,
            "lastSyncedAt":row.1,"lastError":row.2,"authKind":row.3
        }),
        None => json!({"configured":configured,"oauthConfigured":oauth,"connected":false}),
    }))
}

/// Checks the API key against Bing, stores it encrypted, and picks the verified Bing site that
/// matches this site's domain.
#[axum::debug_handler]
async fn connect_bing(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(body): Json<BingConnectRequest>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = bing_config(&s)?;
    let api_key = body.api_key.trim();
    if api_key.is_empty() || api_key.len() > 256 {
        return Err(ApiError::BadRequest(
            "Enter a Bing Webmaster API key".into(),
        ));
    }
    let sites: Vec<BingSite> = bing_request(
        &s,
        config,
        "GetUserSites",
        &BingCredential::ApiKey(api_key),
        None,
        None,
    )
    .await?;
    save_bing_connection(&s, config, site, u, "api_key", api_key, sites).await
}

/// Stores a checked Bing credential (an API key or OAuth refresh token) as the site's connection,
/// matched to the verified Bing site for its domain. Every connect starts a new connection.
async fn save_bing_connection(
    s: &AppState,
    config: &BingConfig,
    site: Uuid,
    user: Uuid,
    auth_kind: &str,
    credential: &str,
    sites: Vec<BingSite>,
) -> Result<Json<Value>, ApiError> {
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1")
        .bind(site)
        .fetch_one(&s.pool)
        .await?;
    let sites: Vec<(String, bool)> = sites
        .into_iter()
        .map(|entry| (entry.url, entry.is_verified))
        .collect();
    let site_url = matching_site_url(&domain, &sites);
    let error = site_url.is_none().then(|| {
        format!("No verified Bing Webmaster site matches {domain}. Add it to Bing below, or add and verify it in Bing Webmaster Tools and connect again.")
    });
    let encrypted =
        encrypt_token(&config.encryption_key, credential).map_err(|_| ApiError::Internal)?;
    // The integration row is written first so its lock orders this against a running sync.
    let mut tx = s.pool.begin().await?;
    // The match is only valid for the domain it was made against.
    let current_domain: String =
        sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR SHARE")
            .bind(site)
            .fetch_one(&mut *tx)
            .await?;
    if current_domain != domain {
        return Err(ApiError::BadRequest(
            "The site domain changed while connecting; connect again".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO bing_webmaster_integrations(
           site_id,site_url,api_key_encrypted,connected_by,last_error,auth_kind
         ) VALUES($1,$2,$3,$4,$5,$6)
         ON CONFLICT(site_id) DO UPDATE SET
           site_url=EXCLUDED.site_url,api_key_encrypted=EXCLUDED.api_key_encrypted,
           connected_by=EXCLUDED.connected_by,last_error=EXCLUDED.last_error,
           auth_kind=EXCLUDED.auth_kind,connection_id=gen_random_uuid(),
           last_synced_at=NULL,updated_at=now()",
    )
    .bind(site)
    .bind(&site_url)
    .bind(encrypted)
    .bind(user)
    .bind(error.as_deref())
    .bind(auth_kind)
    .execute(&mut *tx)
    .await?;
    // A different credential or site makes earlier cached metrics another account's data.
    sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({
        "configured":true,"oauthConfigured":config.oauth.is_some(),"connected":true,
        "siteUrl":site_url,"lastSyncedAt":null,"lastError":error,"authKind":auth_kind
    })))
}

/// Starts a Bing sign-in for the site. Bing does not document returning `state`, so the browser
/// keeps it and hands it back with the code to `complete_bing_oauth`, which checks it.
async fn start_bing_oauth(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let oauth = bing_config(&s)?
        .oauth
        .as_ref()
        .ok_or_else(|| ApiError::BadRequest("Bing sign-in is not configured".into()))?;
    let state = oauth_state();
    // Kept server-side: the browser never sees the verifier, so a code issued for this attempt
    // can only be redeemed by it.
    let verifier = oauth_state();
    sqlx::query(
        "INSERT INTO oauth_states(state_hash,user_id,site_id,expires_at,provider,code_verifier)
         VALUES($1,$2,$3,now()+interval '10 minutes','bing',$4)",
    )
    .bind(state_hash(&state))
    .bind(u)
    .bind(site)
    .bind(&verifier)
    .execute(&s.pool)
    .await?;
    Ok(Json(json!({
        "authorizationUrl":bing_authorization_url(oauth,&state,&pkce_challenge(&verifier)),
        "state":state
    })))
}

#[derive(Deserialize)]
struct BingOAuthComplete {
    code: String,
    state: String,
}

/// Finishes a Bing sign-in: the state must be one this user started for this site, and the
/// code is exchanged for a refresh token that becomes the site's connection.
#[axum::debug_handler]
async fn complete_bing_oauth(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(body): Json<BingOAuthComplete>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = bing_config(&s)?;
    let oauth = config
        .oauth
        .as_ref()
        .ok_or_else(|| ApiError::BadRequest("Bing sign-in is not configured".into()))?;
    let verifier: Option<String> = sqlx::query_scalar(
        "DELETE FROM oauth_states WHERE state_hash=$1 AND user_id=$2 AND site_id=$3
           AND provider='bing' AND expires_at>now() AND code_verifier IS NOT NULL
         RETURNING code_verifier",
    )
    .bind(state_hash(&body.state))
    .bind(u)
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    let verifier = verifier.ok_or_else(|| {
        ApiError::BadRequest("This Bing sign-in expired or was already used. Connect again.".into())
    })?;
    let tokens = bing_token_request(
        &s,
        oauth,
        &[
            ("grant_type", "authorization_code"),
            ("code", &body.code),
            ("redirect_uri", &oauth.redirect_uri),
            ("code_verifier", &verifier),
        ],
    )
    .await?;
    let refresh_token = tokens.refresh_token.ok_or_else(|| {
        ApiError::BadRequest("Bing did not grant ongoing access. Connect again.".into())
    })?;
    let sites: Vec<BingSite> = bing_request(
        &s,
        config,
        "GetUserSites",
        &BingCredential::Bearer(&tokens.access_token),
        None,
        None,
    )
    .await?;
    save_bing_connection(&s, config, site, u, "oauth", &refresh_token, sites).await
}

/// Adds the site's domain to the connected Bing account and returns what to publish to verify it.
#[axum::debug_handler]
async fn add_bing_site(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = bing_config(&s)?;
    let connection = bing_connection(&s, config, site).await?;
    let site_url = site_url_for(&connection.domain);
    let credential = connection.credential();
    // AddSite is a no-op for a site already in the account.
    bing_request::<Value>(
        &s,
        config,
        "AddSite",
        &credential,
        None,
        Some(json!({"siteUrl":site_url})),
    )
    .await?;
    let sites: Vec<BingSite> =
        bing_request(&s, config, "GetUserSites", &credential, None, None).await?;
    let entry = sites
        .iter()
        .find(|entry| same_site_url(&entry.url, &site_url))
        .ok_or_else(|| {
            ApiError::BadRequest("Bing added the site but did not list it; try again".into())
        })?;
    // A site Bing already has verified needs no records; it is attached below.
    let codes = match (&entry.authentication_code, &entry.dns_verification_code) {
        _ if entry.is_verified => None,
        (Some(code), Some(dns_code)) => Some((code, dns_code)),
        _ => {
            return Err(ApiError::BadRequest(
                "Bing did not provide verification codes for the site".into(),
            ))
        }
    };
    // The records are only good for the connection and domain they were issued for; site, then
    // connection, the lock order connect, sync, and domain changes use.
    let mut tx = s.pool.begin().await?;
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR SHARE")
        .bind(site)
        .fetch_one(&mut *tx)
        .await?;
    let current: Option<Uuid> = sqlx::query_scalar(
        "SELECT connection_id FROM bing_webmaster_integrations WHERE site_id=$1 FOR UPDATE",
    )
    .bind(site)
    .fetch_optional(&mut *tx)
    .await?;
    if domain != connection.domain || current != Some(connection.connection_id) {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected or the site changed while adding it; try again"
                .into(),
        ));
    }
    let Some((code, dns_code)) = codes else {
        sqlx::query(
            "UPDATE bing_webmaster_integrations
             SET site_url=$2,last_error=NULL,last_synced_at=NULL,updated_at=now()
             WHERE site_id=$1",
        )
        .bind(site)
        .bind(&entry.url)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
            .bind(site)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(Json(json!({"siteUrl":entry.url,"verified":true})));
    };
    sqlx::query(
        "UPDATE bing_webmaster_integrations
         SET last_error='Publish one of the verification records, then verify the site',
             updated_at=now()
         WHERE site_id=$1 AND site_url IS NULL",
    )
    .bind(site)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut response = verification_methods(&connection.domain, code, dns_code);
    let label = response["dnsRecord"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    // Publish under the site and connection locks (the order connect, sync, and domain changes
    // use): a disconnect, reconnect, or domain change waits until the record is written, and
    // one that came first means this connection's record must not reach DNS.
    let mut tx = s.pool.begin().await?;
    let current_domain: Option<String> =
        sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR SHARE")
            .bind(site)
            .fetch_optional(&mut *tx)
            .await?;
    let current_connection: Option<Uuid> = sqlx::query_scalar(
        "SELECT connection_id FROM bing_webmaster_integrations WHERE site_id=$1 FOR UPDATE",
    )
    .bind(site)
    .fetch_optional(&mut *tx)
    .await?;
    if current_domain.as_deref() != Some(connection.domain.as_str())
        || current_connection != Some(connection.connection_id)
    {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected or the site changed while adding it; try again"
                .into(),
        ));
    }
    // Bing's code becomes a host name, so it must be a plain label.
    response["dnsAutomation"] = if is_dns_label(&label) {
        json!(
            porkbun_add_record(
                &s,
                &mut tx,
                u,
                &connection.domain,
                &format!("{label}.{}", connection.domain),
                "CNAME",
                "verify.bing.com",
            )
            .await?
        )
    } else {
        Value::Null
    };
    tx.commit().await?;
    response["siteUrl"] = json!(entry.url);
    response["verified"] = json!(false);
    Ok(Json(response))
}

/// Asks Bing to verify the added site, then matches the connection to it.
#[axum::debug_handler]
async fn verify_bing_site(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = bing_config(&s)?;
    let connection = bing_connection(&s, config, site).await?;
    let credential = connection.credential();
    let site_url = site_url_for(&connection.domain);
    let verified: bool = bing_request(
        &s,
        config,
        "VerifySite",
        &credential,
        None,
        Some(json!({"siteUrl":site_url})),
    )
    .await?;
    if !verified {
        return Err(ApiError::BadRequest(
            "Bing could not find the verification record yet. DNS changes can take a while to appear; try again shortly.".into(),
        ));
    }
    let sites: Vec<BingSite> =
        bing_request(&s, config, "GetUserSites", &credential, None, None).await?;
    // Save the property that was just verified, not some other verified variant of the domain.
    let matched = sites
        .into_iter()
        .find(|entry| entry.is_verified && same_site_url(&entry.url, &site_url))
        .map(|entry| entry.url)
        .ok_or_else(|| {
            ApiError::BadRequest(
                "Bing verified the site but does not list it as verified yet; try again shortly"
                    .into(),
            )
        })?;
    // Site, then connection: the lock order connect, sync, and domain changes use. Only the
    // connection that was verified, for the domain it was verified against, takes the match.
    let mut tx = s.pool.begin().await?;
    let domain: String = sqlx::query_scalar("SELECT domain FROM sites WHERE id=$1 FOR SHARE")
        .bind(site)
        .fetch_one(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE bing_webmaster_integrations
         SET site_url=$3,last_error=NULL,last_synced_at=NULL,updated_at=now()
         WHERE site_id=$1 AND connection_id=$2",
    )
    .bind(site)
    .bind(connection.connection_id)
    .bind(&matched)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if domain != connection.domain || updated == 0 {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected or the site changed during verification; verify again".into(),
        ));
    }
    sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({"siteUrl":matched,"verified":true})))
}

async fn disconnect_bing(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let mut tx = s.pool.begin().await?;
    sqlx::query("DELETE FROM bing_webmaster_integrations WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the site's cached Bing metrics with everything Bing currently reports (Bing returns
/// its whole retained history, about six months, and takes no date range).
#[axum::debug_handler]
async fn sync_bing(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let config = bing_config(&s)?;
    // Claim a sync generation up front so an older sync that finishes last cannot replace the
    // results of a newer one.
    let claimed: Option<(i64, Uuid)> = sqlx::query_as(
        "UPDATE bing_webmaster_integrations SET sync_generation=sync_generation+1
         WHERE site_id=$1 RETURNING sync_generation,connection_id",
    )
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    let (generation, claimed_connection) = claimed.ok_or(ApiError::NotFound)?;
    let result = sync_bing_claimed(&s, config, site, generation, claimed_connection).await;
    if let Err(error) = &result {
        // Recorded so reports can say the last sync failed, unless a reconnect or a newer
        // sync has since taken over the connection.
        let message = match error {
            ApiError::BadRequest(message) => message.clone(),
            _ => "Bing Webmaster sync failed; try again, and reconnect if this persists".into(),
        };
        sqlx::query(
            "UPDATE bing_webmaster_integrations SET last_error=$4,updated_at=now()
             WHERE site_id=$1 AND connection_id=$2 AND sync_generation=$3",
        )
        .bind(site)
        .bind(claimed_connection)
        .bind(generation)
        .bind(message)
        .execute(&s.pool)
        .await?;
    }
    result
}

/// The rest of a Bing sync, once it holds sync `generation` of `claimed_connection`.
async fn sync_bing_claimed(
    s: &AppState,
    config: &BingConfig,
    site: Uuid,
    generation: i64,
    claimed_connection: Uuid,
) -> Result<Json<Value>, ApiError> {
    let connection = bing_connection(s, config, site).await?;
    // The generation belongs to the connection that claimed it; a reconnect since then starts
    // its own count, so this sync must not run against (or save into) the new connection.
    if connection.connection_id != claimed_connection {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected during sync; sync again".into(),
        ));
    }
    let site_url = connection
        .site_url
        .clone()
        .ok_or_else(|| ApiError::BadRequest("No matching Bing Webmaster site".into()))?;
    let credential = connection.credential();
    let key = &credential;
    let url = Some(site_url.as_str());
    let (queries, pages, traffic) = tokio::try_join!(
        bing_request::<Vec<BingStatsRow>>(s, config, "GetQueryStats", key, url, None),
        bing_request::<Vec<BingStatsRow>>(s, config, "GetPageStats", key, url, None),
        bing_request::<Vec<BingTrafficRow>>(s, config, "GetRankAndTrafficStats", key, url, None),
    )?;
    // An unreadable date means Bing's format changed; fail rather than replace the cache with less.
    let bucket = |value: &str| {
        parse_date(value).ok_or_else(|| {
            tracing::warn!(value, "unreadable Bing Webmaster date");
            ApiError::BadRequest(
                "Bing Webmaster Tools returned a date Slimlytics can't read".into(),
            )
        })
    };
    let mut rows = Vec::new();
    for (kind, stats) in [("query", &queries), ("page", &pages)] {
        for row in stats {
            let date = bucket(&row.date)?;
            // A page that is not an http(s) URL is skipped: it would be rendered as a link.
            let Some(value) = report_value(kind, &row.query) else {
                continue;
            };
            rows.push(BingMetric {
                kind,
                date,
                value,
                clicks: row.clicks,
                impressions: row.impressions,
                position: position(row.avg_impression_position),
                ranked_impressions: 0.0,
            });
        }
    }
    for row in &traffic {
        let date = bucket(&row.date)?;
        rows.push(BingMetric {
            kind: "total",
            date,
            value: String::new(),
            clicks: row.clicks,
            impressions: row.impressions,
            position: None,
            ranked_impressions: 0.0,
        });
    }
    let rows = merge_metrics(rows);
    let mut tx = s.pool.begin().await?;
    // Lock the site before the connection, the order connect and domain changes use, so the
    // metric inserts' foreign-key locks cannot deadlock with a domain change.
    sqlx::query("SELECT 1 FROM sites WHERE id=$1 FOR SHARE")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    // Locking the connection orders this against connect and disconnect, and a key that changed
    // (or a disconnect) while Bing was answering means these results belong to no connection.
    let current: Option<(Uuid, Option<String>, i64)> = sqlx::query_as(
        "SELECT connection_id,site_url,sync_generation FROM bing_webmaster_integrations
         WHERE site_id=$1 FOR UPDATE",
    )
    .bind(site)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((current_connection, current_url, current_generation)) = current else {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was disconnected during sync".into(),
        ));
    };
    if current_connection != connection.connection_id
        || current_url.as_deref() != Some(site_url.as_str())
    {
        return Err(ApiError::BadRequest(
            "Bing Webmaster Tools was reconnected or the site domain changed during sync; sync again".into(),
        ));
    }
    if current_generation != generation {
        return Err(ApiError::BadRequest(
            "A newer Bing Webmaster sync started for this site; its results will be kept".into(),
        ));
    }
    sqlx::query("DELETE FROM bing_webmaster_metrics WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    for row in &rows {
        sqlx::query(
            "INSERT INTO bing_webmaster_metrics(
               site_id,metric_date,kind,value,clicks,impressions,position,ranked_impressions
             ) VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(site)
        .bind(row.date)
        .bind(row.kind)
        .bind(&row.value)
        .bind(row.clicks)
        .bind(row.impressions)
        .bind(row.position)
        .bind(row.ranked_impressions)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "UPDATE bing_webmaster_integrations
         SET last_synced_at=now(),last_error=NULL,updated_at=now() WHERE site_id=$1",
    )
    .bind(site)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"status":"ok","rows":rows.len()})))
}

/// Ranked Bing rows for a dimension: `query` and `page` from their own series, `date` from the
/// daily site totals. Position is weighted by the impressions of rows that have one.
async fn bing_rows(
    pool: &PgPool,
    site: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    dimension: &str,
    limit: i64,
) -> Result<Vec<Value>, ApiError> {
    // Shared by REST and MCP, so both get the same range check (and never a negative LIMIT).
    if to < from || (to - from).num_days() > 366 {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    let (kind, column, order) = match dimension {
        "query" => ("query", "value", "sum(clicks) DESC, sum(impressions) DESC"),
        "page" => ("page", "value", "sum(clicks) DESC, sum(impressions) DESC"),
        "date" => ("total", "metric_date::text", "1"),
        _ => return Err(ApiError::BadRequest("invalid dimension".into())),
    };
    // Daily totals have one row per day, so return the whole range rather than truncating it.
    let limit = if kind == "total" {
        (to - from).num_days() + 1
    } else {
        limit
    };
    let sql = format!(
        "SELECT {column},sum(clicks)::float8,sum(impressions)::float8,
         CASE WHEN sum(impressions)=0 THEN 0 ELSE sum(clicks)/sum(impressions) END::float8,
         COALESCE(sum(position*ranked_impressions) FILTER (WHERE position IS NOT NULL)
           / NULLIF(sum(ranked_impressions) FILTER (WHERE position IS NOT NULL),0),0)::float8,
         sum(ranked_impressions)::float8
         FROM bing_webmaster_metrics
         WHERE site_id=$1 AND kind=$2 AND metric_date BETWEEN $3 AND $4
         GROUP BY 1 ORDER BY {order} LIMIT $5"
    );
    let rows: Vec<(String, f64, f64, f64, f64, f64)> = sqlx::query_as(&sql)
        .bind(site)
        .bind(kind)
        .bind(from)
        .bind(to)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            json!({
                "value":row.0,"clicks":row.1,"impressions":row.2,"ctr":row.3,"position":row.4,
                "rankedImpressions":row.5
            })
        })
        .collect())
}

async fn bing_report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<SearchConsoleReportQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    if q.to < q.from || (q.to - q.from).num_days() > 366 {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    Ok(Json(
        bing_rows(&s.pool, site, q.from, q.to, &q.dimension, limit).await?,
    ))
}

#[cfg(test)]
mod instrumentation_tests {
    #[test]
    fn event_names_cannot_close_an_inline_script() {
        let literal = super::js_string_literal("signup</script><b>&");
        assert_eq!(literal, r#""signup\u003c/script\u003e\u003cb\u003e\u0026""#);
        assert!(!literal.contains('<'));
        assert_eq!(super::js_string_literal("signup"), r#""signup""#);
    }
}

#[derive(Deserialize)]
struct McpRequest {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn mcp_response(id: Option<Value>, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id.unwrap_or(Value::Null),"result":result})
}

fn mcp_protocol_error(id: Option<Value>, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id.unwrap_or(Value::Null),"error":{"code":code,"message":message}})
}

fn mcp_tool_result(data: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".into());
    json!({
        "content":[{"type":"text","text":text}],
        "structuredContent":data,
        "isError":is_error
    })
}

fn mcp_tools() -> Value {
    json!([
      {"name":"setup_site","description":"Create or reuse a site by domain and return first-party tracker installation configuration. Install the returned proxy routes and script in the website, preserving consent and DNT. The proxy configuration reads the proxy key from the SLIMLYTICS_PROXY_KEY environment variable; proxyKey is returned only when the site is newly created, so store it in private deployment config, never in the repository.","inputSchema":{"type":"object","required":["name","domain"],"additionalProperties":false,"properties":{"name":{"type":"string"},"domain":{"type":"string"},"timezone":{"type":"string","default":"UTC"},"allowedOrigins":{"type":"array","items":{"type":"string"}},"retentionDays":{"type":"integer","default":365},"serverType":{"type":"string","enum":["caddy","nginx","apache"]}}},"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true}},
      {"name":"tracking_setup","description":"Get first-party script, reverse proxy configuration and verification URLs for an existing site. The proxy configuration reads the proxy key from the SLIMLYTICS_PROXY_KEY environment variable; the key itself is not returned (only its last four characters), so ask the site owner to copy it from the dashboard.","inputSchema":{"type":"object","required":["siteId"],"additionalProperties":false,"properties":{"siteId":{"type":"string","format":"uuid"}}},"annotations":{"readOnlyHint":true}},
      {
        "name":"list_sites",
        "description":"List analytics sites available to this account, with each site's timezone, retention and trackingStartedAt (earliest retained event; ranges before it have no data). Does not expose collection write keys.",
        "inputSchema":{"type":"object","additionalProperties":false},
        "outputSchema":{"type":"object","required":["sites"],"properties":{"sites":{"type":"array"}}},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"analytics_summary",
        "description":"Get deterministic overview metrics, comparisons, top pages, definitions, and data freshness for one site and explicit inclusive dates. filters narrow every metric to matching events (for example source eq google, or page starts_with /blog/). coverage gives the earliest retained event and effectiveFrom, the first requested day that can have data (it does not say every later day has data); comparison says whether the preceding period can be compared and why change_percent is null when it cannot.",
        "inputSchema":{
          "type":"object","required":["siteId","from","to"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "from":{"type":"string","format":"date"},
            "to":{"type":"string","format":"date"},
            "filters":filters_schema(EVENT_DIMENSIONS),
            "propertyKey":{"type":"string","minLength":1,"maxLength":100,"description":"The custom event property event_property reads, such as plan or cluster."},
            "traffic":{"type":"string","enum":["human","suspected","all"],"default":"human","description":"human (default): people only. suspected: people plus likely automated traffic (hosting networks, webdriver, rapid browsing). all: also declared crawlers."}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"dimension_report",
        "description":"Rank page views, visitors and sessions by a dimension (such as page, hostname, source or country), or custom events by event_name or by an event_property value (with propertyKey), including channel, source_name, and entry_page, exit_page, entry_source and entry_channel: each session's first and last page and its landing source and channel, with bounceRate) for one site and explicit inclusive dates. Time dimensions (date, week, month, hour, in the site's timezone) as the primary dimension return a time series in time order; date without secondaryDimension includes every day of the range. Optionally break rows down by secondaryDimension (for example page by source) and narrow them with filters (for example page starts_with /blog/).",
        "inputSchema":{
          "type":"object","required":["siteId","from","to","dimension"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "from":{"type":"string","format":"date"},
            "to":{"type":"string","format":"date"},
            "dimension":{"type":"string","enum":dimension_names(EVENT_DIMENSIONS)},
            "secondaryDimension":{"type":"string","enum":dimension_names(EVENT_DIMENSIONS),"description":"Break each row down by a second dimension, such as page by source."},
            "filters":filters_schema(EVENT_DIMENSIONS),
            "propertyKey":{"type":"string","minLength":1,"maxLength":100,"description":"The custom event property event_property reads, such as plan or cluster."},
            "traffic":{"type":"string","enum":["human","suspected","all"],"default":"human","description":"human (default): people only. suspected: people plus likely automated traffic (hosting networks, webdriver, rapid browsing). all: also declared crawlers."},
            "limit":{"type":"integer","minimum":1,"maximum":MAX_TIME_ROWS,"description":"Rows to return: default 100 and at most 500, except with a time dimension (as dimension or secondaryDimension), which defaults to and allows up to 9175 so a whole series usually fits; truncated says when rows were cut."}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"search_console_report",
        "description":"Get cached Google Search Console clicks, impressions, CTR, and weighted position with explicit dates. status says why rows may be empty (not_configured, not_connected, no_property, sync_pending, error, ok) and statusMessage says what to do; check it before reporting an empty result as no search traffic. lastSyncedAt, lastError, propertyUrl and cachedRange (the dates the cache holds) are included.",
        "inputSchema":{
          "type":"object","required":["siteId","from","to"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "from":{"type":"string","format":"date"},
            "to":{"type":"string","format":"date"},
            "dimension":{"type":"string","enum":dimension_names(SEARCH_CONSOLE_DIMENSIONS),"default":"query"},
            "secondaryDimension":{"type":"string","enum":dimension_names(SEARCH_CONSOLE_DIMENSIONS),"description":"Break each row down by a second dimension, such as query by page."},
            "filters":filters_schema(SEARCH_CONSOLE_DIMENSIONS),
            "limit":{"type":"integer","minimum":1,"maximum":MAX_TIME_ROWS,"description":"Rows to return: default 100 and at most 500, except with a time dimension (as dimension or secondaryDimension), which defaults to and allows up to 9175 so a whole series usually fits; truncated says when rows were cut."}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"bing_webmaster_report",
        "description":"Get cached Bing Webmaster Tools clicks, impressions, CTR, and weighted position with explicit dates. Bing data also covers search engines built on Bing's index, such as DuckDuckGo, Yahoo, and Ecosia. Query and page rows come in roughly weekly buckets, so date ranges shorter than a week can be uneven; date rows are daily site totals. status says why rows may be empty (not_configured, not_connected, no_property, sync_pending, error, ok) and statusMessage says what to do; lastSyncedAt, lastError, siteUrl and cachedRange are included.",
        "inputSchema":{
          "type":"object","required":["siteId","from","to"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "from":{"type":"string","format":"date"},
            "to":{"type":"string","format":"date"},
            "dimension":{"type":"string","enum":["query","page","date"],"default":"query"},
            "limit":{"type":"integer","minimum":1,"maximum":500,"default":100}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"list_goals",
        "description":"List a site's goals (what counts as a conversion) with all-time conversions. Each goal matches one event name (a custom event such as signup, or pageview) and an optional SQL LIKE path pattern.",
        "inputSchema":{
          "type":"object","required":["siteId"],"additionalProperties":false,
          "properties":{"siteId":{"type":"string","format":"uuid"}}
        },
        "outputSchema":{"type":"object","required":["goals"],"properties":{"goals":{"type":"array"}}},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"create_goal",
        "description":"Create a conversion goal, or return the existing goal with the same name and definition (safe to repeat). For a signup, purchase or other action, use a custom event name the website sends with window.Slimlytics.event(name) (for example eventName signup). To count visits to a page instead, use eventName pageview with pathPattern, a SQL LIKE pattern such as /welcome%. Matching events already collected are counted too. Returns how to send the event from the website.",
        "inputSchema":{
          "type":"object","required":["siteId","name","eventName"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "name":{"type":"string","minLength":1,"maxLength":120,"description":"Display name, unique per site, such as Signup."},
            "eventName":{"type":"string","minLength":1,"maxLength":120,"description":"Exact event name to match, such as signup or pageview."},
            "pathPattern":{"type":"string","maxLength":512,"description":"Optional SQL LIKE pattern on the page path, starting with / or %."}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true}
      },
      {
        "name":"delete_goal",
        "description":"Delete a goal and its recorded conversions. The underlying events are kept, so creating the goal again restores its history.",
        "inputSchema":{
          "type":"object","required":["siteId","goalId"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "goalId":{"type":"string","format":"uuid"}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":true}
      },
      {
        "name":"conversions_report",
        "description":"Conversions for each goal (signups, purchases, key pages) over explicit inclusive site-local dates: conversions, unique converters and conversion rate against the preceding period, daily rows, top first-touch sources and campaigns, channels and landing pages, and the most recent conversions with their page, source, country, device and event properties.",
        "inputSchema":{
          "type":"object","required":["siteId","from","to"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "from":{"type":"string","format":"date"},
            "to":{"type":"string","format":"date"},
            "goalId":{"type":"string","format":"uuid","description":"Only this goal."},
            "limit":{"type":"integer","minimum":0,"maximum":500,"default":50,"description":"Most recent conversions to list."}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      },
      {
        "name":"marketing_brief",
        "description":"Generate the same evidence-rich completed-day marketing brief used by scheduled webhook delivery.",
        "inputSchema":{
          "type":"object","required":["siteId"],"additionalProperties":false,
          "properties":{
            "siteId":{"type":"string","format":"uuid"},
            "days":{"type":"integer","minimum":1,"maximum":90,"default":7}
          }
        },
        "outputSchema":{"type":"object"},
        "annotations":{"readOnlyHint":true,"idempotentHint":true}
      }
    ])
}

fn mcp_argument<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, ApiError> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest(format!("{name} is required")))
}

fn mcp_site(arguments: &Value) -> Result<Uuid, ApiError> {
    Uuid::parse_str(mcp_argument(arguments, "siteId")?)
        .map_err(|_| ApiError::BadRequest("invalid siteId".into()))
}

/// How a website sends the events a goal counts, returned by `create_goal` so an agent can
/// instrument the site. Never includes the server write key.
/// A JavaScript string literal that is also safe inside an inline `<script>` element.
fn js_string_literal(value: &str) -> String {
    serde_json::to_string(value)
        .unwrap_or_default()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn goal_instrumentation(goal: &Goal, analytics_origin: &str) -> Value {
    let name = serde_json::to_string(&goal.event_name).unwrap_or_default();
    let js_name = js_string_literal(&goal.event_name);
    if goal.event_name == "pageview" {
        return json!({
            "kind":"pageview",
            "notes":[
                "The installed tracker already sends page views; no code change is needed.",
                format!("Completions count page views whose path matches {}.", goal.path_pattern.as_deref().unwrap_or("any path"))
            ]
        });
    }
    // A custom-event goal with a path pattern only counts events sent from matching pages.
    let path_note = goal.path_pattern.as_deref().map(|pattern| {
        format!("This goal only counts {name} events whose page path matches the SQL LIKE pattern {pattern} (% matches any characters), so send it from such a page URL.")
    });
    let with_path =
        |notes: Vec<String>| -> Vec<String> { path_note.iter().cloned().chain(notes).collect() };
    let server = if valid_server_event_name(&goal.event_name) {
        json!({
            "url":format!("{analytics_origin}/api/ingest"),
            "method":"POST",
            "headers":{"Content-Type":"application/json","X-Slimlytics-Server-Key":"${SLIMLYTICS_SERVER_KEY}"},
            "body":{"events":[{
                "eventName":goal.event_name,
                "url":"https://<site domain>/<page where it happened>",
                "clientIp":"<visitor IP from the request>",
                "userAgent":"<visitor User-Agent from the request>",
                "idempotencyKey":"<unique id, for example signup:<account id>>",
                "confirmed":true,
                "properties":{"plan":"pro"}
            }]},
            "notes":with_path(vec![
                "Use this when the action is confirmed on the server, so ad blockers cannot drop it.",
                "SLIMLYTICS_SERVER_KEY is the site's server key from the Slimlytics dashboard; keep it in private server config, never in the repository or browser code.",
                "url must be on the site's exact domain. Forward the visitor's real IP and User-Agent: they tie the conversion to the visitor's source.",
                "confirmed: true says your server confirmed the action, so it is counted even when the User-Agent looks automated (an app's HTTP client, a link preview). Without it, a bot-like User-Agent excludes the event from goals. It is refused on pageview events, which keep bot filtering.",
                "properties is optional and works like browser event properties: an object of flat values up to 16 KB serialized; never send names, emails or other personal data. A numeric revenue, with an optional three-letter currency (for example {\"plan\":\"pro\",\"revenue\":9.99,\"currency\":\"USD\"}), is recorded as revenue; a revenue string is not.",
                "Honor the same privacy choices as the browser tracker: do not send the event when the visitor has not given analytics consent, or when the request carries DNT: 1 or Sec-GPC: 1."
            ].into_iter().map(String::from).collect())
        })
    } else {
        json!({
            "available":false,
            "notes":["Server ingestion accepts event names of at most 64 letters, digits, '_', '-' or '.'. Use such a name for this goal to send it from the server."]
        })
    };
    json!({
        "kind":"customEvent",
        "browser":{
            "code":format!(
                "// Sends a Slimlytics event once the tracker has loaded.\nfunction slimlyticsEvent(name, properties) {{\n  if (window.Slimlytics) return window.Slimlytics.event(name, properties);\n  // The snippet is async; the page load event fires after it runs.\n  if (document.readyState !== 'complete') {{\n    window.addEventListener('load', () => window.Slimlytics?.event(name, properties), {{ once: true }});\n  }}\n}}\nslimlyticsEvent({js_name});"
            ),
            "withProperties":format!("slimlyticsEvent({js_name}, {{ plan: 'free' }});"),
            "notes":with_path(vec![
                "Call it once the action succeeds (for example after the signup request returns), on a page that loads the site's Slimlytics snippet.",
                "The snippet loads asynchronously, so the helper waits for the page load event when the tracker is not ready yet. A deferred call records the page the visitor is on when it runs: in a single-page app, a path-restricted goal only counts it if the visitor is still on a matching route.",
                "Browser delivery is best effort: an event can be lost if the page unloads before it is sent, and consent, Do Not Track, Global Privacy Control and ad blockers can prevent it. For conversions that must be counted, such as signups and purchases, prefer server ingestion.",
                "Properties are optional flat values; never send names, emails or other personal data."
            ].into_iter().map(String::from).collect())
        },
        "server":server
    })
}

fn mcp_site_and_range(
    arguments: &Value,
) -> Result<(Uuid, chrono::NaiveDate, chrono::NaiveDate), ApiError> {
    let site = Uuid::parse_str(mcp_argument(arguments, "siteId")?)
        .map_err(|_| ApiError::BadRequest("invalid siteId".into()))?;
    let from = chrono::NaiveDate::parse_from_str(mcp_argument(arguments, "from")?, "%Y-%m-%d")
        .map_err(|_| ApiError::BadRequest("invalid from date".into()))?;
    let to = chrono::NaiveDate::parse_from_str(mcp_argument(arguments, "to")?, "%Y-%m-%d")
        .map_err(|_| ApiError::BadRequest("invalid to date".into()))?;
    Ok((site, from, to))
}

/// The `filters` argument, validated against `dimensions`.
fn mcp_filters(
    dimensions: &'static [ReportDimension],
    arguments: &Value,
) -> Result<Vec<ReportFilter>, ApiError> {
    parse_filters(dimensions, arguments.get("filters")).map_err(ApiError::BadRequest)
}

/// The optional `secondaryDimension` argument; it must differ from the primary dimension.
fn mcp_secondary_dimension(
    dimensions: &'static [ReportDimension],
    arguments: &Value,
    primary: &'static ReportDimension,
) -> Result<Option<&'static ReportDimension>, ApiError> {
    let Some(name) = arguments.get("secondaryDimension") else {
        return Ok(None);
    };
    let secondary = name
        .as_str()
        .and_then(|name| find_dimension(dimensions, name))
        .ok_or_else(|| ApiError::BadRequest("invalid secondaryDimension".into()))?;
    if secondary == primary {
        return Err(ApiError::BadRequest(
            "secondaryDimension must differ from dimension".into(),
        ));
    }
    Ok(Some(secondary))
}

/// `FROM … WHERE …` for a site's human events in [$2, $3) (site $1) that match `filters`.
/// $4 is the site's timezone, which time dimensions bucket by, and $5 its internal referrer
/// hosts (`internal_referrer_hosts`), and $6 the event property key event_property reads
/// (`mcp_property_key`); filter placeholders follow from $7. When a filter or one of `dimensions` is about sessions, each event also carries its
/// session's `entry_page`, `exit_page` and `session_page_views` (from the session's page views
/// in the range). Returns the clause, its binds, and the next placeholder.
fn mcp_event_scope(
    filters: &[ReportFilter],
    dimensions: &[&ReportDimension],
    traffic: TrafficView,
) -> (String, Vec<FilterBind>, usize) {
    let mut next = 7;
    let (conditions, binds) = filter_conditions(filters, &mut next);
    let source = if mcp_needs_sessions(filters, dimensions) {
        // The session's landing source uses the same definition as the source dimension.
        let source = find_dimension(EVENT_DIMENSIONS, "source").map_or("NULL", |d| d.sql);
        let channel = find_dimension(EVENT_DIMENSIONS, "channel").map_or("NULL", |d| d.sql);
        format!(
            "(SELECT ev.*,s.entry_page,s.exit_page,s.entry_source,s.entry_channel,
                COALESCE(s.page_views,0) session_page_views
              FROM events ev
              LEFT JOIN (
                SELECT session_id,
                  (array_agg(path ORDER BY occurred_at,id))[1] entry_page,
                  (array_agg(path ORDER BY occurred_at DESC,id DESC))[1] exit_page,
                  (array_agg({source} ORDER BY occurred_at,id))[1] entry_source,
                  (array_agg({channel} ORDER BY occurred_at,id))[1] entry_channel,
                  count(*) page_views
                FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
                  AND traffic_class='human' AND event_name='pageview'
                GROUP BY session_id
              ) s ON s.session_id=ev.session_id
              WHERE ev.site_id=$1 AND ev.occurred_at >= $2 AND ev.occurred_at < $3) events"
        )
    } else {
        "events".to_owned()
    };
    // The traffic view swaps the human-only predicate (filter SQL never contains it).
    (
        traffic
            .apply(&format!(
                "FROM {source} WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
               AND traffic_class='human' AND $4::text IS NOT NULL
               AND $5::text[] IS NOT NULL AND $6::text IS NOT NULL{conditions}"
            ))
            .into_owned(),
        binds,
        next,
    )
}

/// The `propertyKey` argument: the event property event_property reads. Required when an
/// event_property dimension or filter is used; bound as $6 (empty otherwise).
fn mcp_property_key(
    arguments: &Value,
    filters: &[ReportFilter],
    dimensions: &[&ReportDimension],
) -> Result<String, ApiError> {
    let used = filters
        .iter()
        .map(|filter| filter.dimension)
        .chain(dimensions.iter().copied())
        .any(|dimension| dimension.name == "event_property");
    let key = match arguments.get("propertyKey") {
        None => String::new(),
        Some(Value::String(key))
            if !key.is_empty() && key.chars().count() <= 100 && !key.contains('\0') =>
        {
            key.clone()
        }
        Some(_) => {
            return Err(ApiError::BadRequest(
                "propertyKey must be a property name of 1 to 100 characters".into(),
            ))
        }
    };
    if used && key.is_empty() {
        return Err(ApiError::BadRequest(
            "propertyKey is required with the event_property dimension".into(),
        ));
    }
    Ok(key)
}

/// The `traffic` argument: human (default), suspected (people plus likely automated traffic)
/// or all (also declared crawlers).
fn mcp_traffic(arguments: &Value) -> Result<TrafficView, ApiError> {
    match arguments.get("traffic") {
        None => Ok(TrafficView::Human),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|_| ApiError::BadRequest("traffic must be human, suspected or all".into())),
    }
}

/// How a traffic view is described in reports.
fn traffic_name(traffic: TrafficView) -> &'static str {
    match traffic {
        TrafficView::Human => "human",
        TrafficView::Suspected => "suspected",
        TrafficView::All => "all",
    }
}

fn mcp_needs_sessions(filters: &[ReportFilter], dimensions: &[&ReportDimension]) -> bool {
    filters
        .iter()
        .map(|filter| filter.dimension)
        .chain(dimensions.iter().copied())
        .any(is_session_dimension)
}

/// The JSON schema of a `filters` argument over `dimensions`.
fn filters_schema(dimensions: &[ReportDimension]) -> Value {
    json!({
      "type":"array","maxItems":MAX_FILTERS,
      "description":"Only count rows matching every filter. value is a string, or a list of strings for in and not_in. Values compare with what reports show, such as (direct) or unknown; contains and not_contains ignore case, other operators are exact.",
      // in and not_in take a list; every other operator takes one string.
      "items":{"oneOf":[
        {
          "type":"object","required":["dimension","op","value"],"additionalProperties":false,
          "properties":{
            "dimension":{"type":"string","enum":dimension_names(dimensions)},
            "op":{"type":"string","enum":FILTER_OPS.iter().filter(|op| !matches!(**op, "in" | "not_in")).collect::<Vec<_>>()},
            "value":{"type":"string","maxLength":MAX_FILTER_VALUE_LENGTH}
          }
        },
        {
          "type":"object","required":["dimension","op","value"],"additionalProperties":false,
          "properties":{
            "dimension":{"type":"string","enum":dimension_names(dimensions)},
            "op":{"type":"string","enum":["in","not_in"]},
            "value":{"type":"array","items":{"type":"string","maxLength":MAX_FILTER_VALUE_LENGTH},
             "minItems":1,"maxItems":MAX_FILTER_VALUES}
          }
        }
      ]}
    })
}

async fn mcp_analytics_summary(
    state: &AppState,
    user: Uuid,
    arguments: &Value,
) -> Result<(Uuid, Value), ApiError> {
    let (site, from, to) = mcp_site_and_range(arguments)?;
    require_site(&state.pool, user, site, false).await?;
    let filters = mcp_filters(EVENT_DIMENSIONS, arguments)?;
    let ((start, end, prior), timezone) = bounds(&state.pool, site, from, to).await?;
    let internal = internal_referrer_hosts(&state.pool, site).await?;
    let property_key = mcp_property_key(arguments, &filters, &[])?;
    let traffic = mcp_traffic(arguments)?;
    let (scope, binds, _) = mcp_event_scope(&filters, &[], traffic);
    // With a session filter, a session's bounce counts all its page views in the range, not
    // only those the filters keep, as dimension_report's bounceRate does.
    let session_page_views = if mcp_needs_sessions(&filters, &[]) {
        "max(session_page_views)"
    } else {
        "count(*) FILTER(WHERE event_name='pageview')"
    };
    // Read before the counts, so every event up to dataThrough is counted.
    let data_through = data_through(&state.pool, site).await?;
    // Human, likely automated and declared-bot traffic side by side, under the same filters.
    let (all_scope, all_binds, _) = mcp_event_scope(&filters, &[], TrafficView::All);
    let breakdown_sql = format!(
        "SELECT CASE WHEN traffic_class::text='human' THEN 'human'
           WHEN bot_reason IS NOT NULL THEN 'likelyAutomated' ELSE 'declaredBots' END,
         bot_reason,count(*) FILTER(WHERE event_name='pageview')::bigint,
         count(DISTINCT visitor_id)::bigint
         {all_scope} GROUP BY GROUPING SETS ((1),(1,2))"
    );
    let breakdown_rows: Vec<(String, Option<String>, i64, i64)> = bind_all(
        sqlx::query_as(&breakdown_sql)
            .bind(site)
            .bind(start)
            .bind(end)
            .bind(sql_timezone(&timezone))
            .bind(&internal)
            .bind(&property_key),
        &all_binds,
    )
    .fetch_all(&state.pool)
    .await?;
    let mut breakdown = json!({
        "human":{"pageViews":0,"visitors":0},
        "likelyAutomated":{"pageViews":0,"visitors":0,"byReason":{}},
        "declaredBots":{"pageViews":0,"visitors":0}
    });
    for (class, reason, views, visitors) in breakdown_rows {
        match reason {
            Some(reason) => breakdown[&class]["byReason"][reason] = json!(views),
            None => {
                breakdown[&class]["pageViews"] = json!(views);
                breakdown[&class]["visitors"] = json!(visitors);
            }
        }
    }
    let counts_sql = format!(
        "SELECT count(*) FILTER(WHERE event_name='pageview'),count(DISTINCT visitor_id),
           count(DISTINCT session_id),count(*) FILTER(WHERE event_name<>'pageview')
         {scope}"
    );
    let counts = |from: DateTime<Utc>, to: DateTime<Utc>| {
        bind_all(
            sqlx::query_as::<_, (i64, i64, i64, i64)>(&counts_sql)
                .bind(site)
                .bind(from)
                .bind(to)
                .bind(sql_timezone(&timezone))
                .bind(&internal)
                .bind(&property_key),
            &binds,
        )
        .fetch_one(&state.pool)
    };
    let current = counts(start, end).await?;
    let previous = counts(prior, start).await?;
    let engagement_sql = format!(
        "SELECT
           COALESCE(100.0*count(*) FILTER(WHERE page_views=1)/NULLIF(count(*),0),0)::float8,
           COALESCE(avg(duration_seconds),0)::float8
         FROM (
           SELECT session_id,count(*) FILTER(WHERE event_name='pageview') matched_views,
             {session_page_views} page_views,
             EXTRACT(EPOCH FROM max(occurred_at)-min(occurred_at)) duration_seconds
           {scope} GROUP BY session_id
         ) sessions WHERE matched_views>0"
    );
    let engagement: (f64, f64) = bind_all(
        sqlx::query_as(&engagement_sql)
            .bind(site)
            .bind(start)
            .bind(end)
            .bind(sql_timezone(&timezone))
            .bind(&internal)
            .bind(&property_key),
        &binds,
    )
    .fetch_one(&state.pool)
    .await?;
    let top_pages_sql = format!(
        "SELECT path value,count(*)::bigint views,count(DISTINCT visitor_id)::bigint visitors
         {scope} AND event_name='pageview'
         GROUP BY path ORDER BY views DESC,path LIMIT 10"
    );
    let top_pages: Vec<ReportRow> = bind_all(
        sqlx::query_as(&top_pages_sql)
            .bind(site)
            .bind(start)
            .bind(end)
            .bind(sql_timezone(&timezone))
            .bind(&internal)
            .bind(&property_key),
        &binds,
    )
    .fetch_all(&state.pool)
    .await?;
    let started = tracking_start(&state.pool, site, &timezone).await?;
    let previous_has_events = previous.0 + previous.1 + previous.3 > 0;
    Ok((
        site,
        json!({
          "siteId":site,"from":from,"to":to,"timezone":timezone,
          "generatedAt":Utc::now(),"dataThrough":data_through,
          "coverage":coverage_json(started, from, to),
          "comparison":comparison_json(started, prior, from, to, previous_has_events, !filters.is_empty()),
          "metrics":{
            "pageViews":metric(current.0,previous.0),
            "visitors":metric(current.1,previous.1),
            "sessions":metric(current.2,previous.2),
            "customEvents":metric(current.3,previous.3),
            "bounceRate":engagement.0,
            "averageSessionDurationSeconds":engagement.1
          },
          "topPages":top_pages,
          "traffic":traffic_name(traffic),
          "trafficBreakdown":breakdown,
          "filters":describe_filters(&filters),
          "propertyKey":(!property_key.is_empty()).then_some(&property_key),
          "definitions":{
            "filters":"Only events matching every filter are counted, in both periods; sessions, bounce rate and duration are computed from those events. With an entry_page, exit_page, entry_source or entry_channel filter, a session that has a matching page view bounces only if it had one page view in the whole range.",
            "traffic":"Which traffic the metrics count: human (default), suspected (people plus likely automated traffic) or all (also declared crawlers). trafficBreakdown always shows all three for the same filters (a session filter such as entry_page there considers each session's page views of every class): likelyAutomated is traffic a heuristic flagged (datacenter: a cloud or hosting network; webdriver; unparseable-ua; rapid browsing), declaredBots are crawlers that name themselves.",
            "pageViews":"Page view events in the traffic view (human by default); dimension_report rows for the same dates, filters and stored events sum to it when not truncated.",
            "customEvents":"Events other than page views in the traffic view.",
            "visitor":"Distinct site-scoped rotating visitor identifier among events in the traffic view (human by default).",
            "session":"Distinct 30-minute-window session identifier among events in the traffic view.",
            "bounceRate":"Percent of sessions in the traffic view with exactly one page view.",
            "comparison":"Immediately preceding date range with the same number of site-local calendar days; see the comparison field for whether it has data.",
            "change_percent":"Null when that metric's previous value is zero (for example no custom events before), even when comparison.available is true.",
            "trackingStartedAt":"Earliest retained event for the site; older events may have been removed by retention."
          },
          "evidence":{
            "source":"Slimlytics event store",
            "trafficClass":traffic_name(traffic),
            "dateBoundary":"site-local inclusive dates",
            "freshnessField":"dataThrough"
          }
        }),
    ))
}

/// When a site's tracking began: its earliest retained event, as an instant and as a
/// site-local date. Older events may have been removed by retention.
async fn tracking_start(
    pool: &PgPool,
    site: Uuid,
    timezone: &str,
) -> Result<(Option<DateTime<Utc>>, Option<NaiveDate>), ApiError> {
    let started_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT min(occurred_at) FROM events WHERE site_id=$1")
            .bind(site)
            .fetch_one(pool)
            .await?;
    let zone: chrono_tz::Tz = timezone
        .parse()
        .map_err(|_| ApiError::BadRequest("invalid site timezone".into()))?;
    Ok((
        started_at,
        started_at.map(|at| at.with_timezone(&zone).date_naive()),
    ))
}

/// Which part of `from..=to` (site-local dates) has data, so a range that starts before
/// tracking began is never mistaken for a quiet period.
fn coverage_json(
    (started_at, started_on): (Option<DateTime<Utc>>, Option<NaiveDate>),
    from: NaiveDate,
    to: NaiveDate,
) -> Value {
    let (effective_from, note) = match started_on {
        None => (
            None,
            Some("No events are stored for this site: none have been recorded yet, or retention has removed them.".to_owned()),
        ),
        Some(start) if start > to => (
            None,
            Some(format!(
                "The earliest retained event is on {start}, after this range, so it has no data."
            )),
        ),
        Some(start) if start > from => (
            Some(start),
            Some(format!(
                "The earliest retained event is on {start} (tracking started then, or retention removed older events), so this range has data only from {start}."
            )),
        ),
        Some(_) => (Some(from), None),
    };
    json!({
        "trackingStartedAt":started_at,
        "requestedFrom":from,
        "effectiveFrom":effective_from,
        "note":note
    })
}

/// The comparison period of `from..=to` and whether it can be compared: when it has no data,
/// change percentages are null and `reason` says why.
fn comparison_json(
    (started_at, started_on): (Option<DateTime<Utc>>, Option<NaiveDate>),
    prior_start: DateTime<Utc>,
    from: NaiveDate,
    to: NaiveDate,
    previous_has_events: bool,
    filtered: bool,
) -> Value {
    let days = (to - from).num_days() + 1;
    let prior_from = from - ChronoDuration::days(days);
    let prior_to = from - ChronoDuration::days(1);
    let (available, reason) = match started_on {
        None => (
            false,
            Some("No events are stored for this site: none have been recorded yet, or retention has removed them.".to_owned()),
        ),
        Some(start) if start > prior_to => (
            false,
            Some(format!(
                "No data in the previous period (earliest retained event: {start}, when tracking started or retention cut off), so change percentages are null."
            )),
        ),
        _ if !previous_has_events && filtered => (
            false,
            Some("No human traffic in the previous period matches the filters, so change percentages are null.".to_owned()),
        ),
        _ if !previous_has_events => (
            false,
            Some("The previous period has no human traffic, so change percentages are null.".to_owned()),
        ),
        // Partial when the earliest retained event comes after the period's first instant,
        // even late on its first day.
        Some(start) if started_at.is_some_and(|at| at > prior_start) => (
            true,
            Some(format!(
                "The previous period is partial: the earliest retained event is on {start}, so it has data only from then to {prior_to}."
            )),
        ),
        Some(_) => (true, None),
    };
    json!({"from":prior_from,"to":prior_to,"available":available,"reason":reason})
}

/// When the newest stored event for a site arrived: the freshness every event report states.
async fn data_through(pool: &PgPool, site: Uuid) -> Result<Option<DateTime<Utc>>, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT max(received_at) FROM events WHERE site_id=$1")
            .bind(site)
            .fetch_one(pool)
            .await?,
    )
}

async fn mcp_dimension_report(
    state: &AppState,
    user: Uuid,
    arguments: &Value,
) -> Result<(Uuid, Value), ApiError> {
    let (site, from, to) = mcp_site_and_range(arguments)?;
    require_site(&state.pool, user, site, false).await?;
    let ((start, end, _), timezone) = bounds(&state.pool, site, from, to).await?;
    let dimension = mcp_argument(arguments, "dimension")?;
    let column = find_dimension(EVENT_DIMENSIONS, dimension)
        .ok_or_else(|| ApiError::BadRequest("invalid dimension".into()))?;
    let secondary = mcp_secondary_dimension(EVENT_DIMENSIONS, arguments, column)?;
    let filters = mcp_filters(EVENT_DIMENSIONS, arguments)?;
    // A time series returns every bucket of the range (at most 366 days of hours) unless
    // limited; other dimensions default to the top 100.
    let (default_limit, max_limit) = if column.time || secondary.is_some_and(|d| d.time) {
        (MAX_TIME_ROWS, MAX_TIME_ROWS)
    } else {
        (100, 500)
    };
    let limit = arguments
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(default_limit)
        .clamp(1, max_limit);
    let dimensions: Vec<&ReportDimension> = std::iter::once(column).chain(secondary).collect();
    let sessions = mcp_needs_sessions(&filters, &dimensions);
    let internal = internal_referrer_hosts(&state.pool, site).await?;
    let property_key = mcp_property_key(arguments, &filters, &dimensions)?;
    let traffic = mcp_traffic(arguments)?;
    let (scope, binds, next) = mcp_event_scope(&filters, &dimensions, traffic);
    // Event dimensions count custom events; every other dimension counts page views.
    let events = column.name.starts_with("event_");
    // Rows count page views, like analytics_summary's pageViews and topPages, so they
    // reconcile. A plain time series stands in for a daily summary, so its visitors and
    // sessions count every human event, as the summary's do.
    let series = column.time && secondary.is_none();
    let sql = format!(
        "SELECT ({})::text value,({})::text secondary,
         count(*) FILTER(WHERE {counted})::bigint views,
         count(DISTINCT visitor_id)::bigint visitors,count(DISTINCT session_id)::bigint sessions,
         {bounce} bounce_rate
         {scope}{pageviews}
         GROUP BY 1,2 ORDER BY {order} LIMIT ${next}",
        column.sql,
        secondary.map_or("NULL", |dimension| dimension.sql),
        // Sessions in the row with exactly one page view in the range.
        // Rows of custom events judge their sessions by their page views in the range.
        bounce = match (sessions, events) {
            (false, _) => "NULL::float8",
            (true, true) => {
                "(100.0*count(DISTINCT session_id) FILTER(WHERE session_page_views=1)
                  /NULLIF(count(DISTINCT session_id) FILTER(WHERE session_page_views>0),0))::float8"
            }
            (true, false) => {
                "(100.0*count(DISTINCT session_id)
                    FILTER(WHERE session_page_views=1 AND event_name='pageview')
                  /NULLIF(count(DISTINCT session_id) FILTER(WHERE event_name='pageview'),0))::float8"
            }
        },
        counted = if events {
            "event_name<>'pageview'"
        } else {
            "event_name='pageview'"
        },
        pageviews = if series {
            ""
        } else if events {
            " AND event_name<>'pageview'"
        } else {
            " AND event_name='pageview'"
        },
        // Time buckets order by when they happened, so a repeated local hour on the day
        // clocks fall back sorts correctly; anything else ranks by views.
        order = if column.time {
            "min(occurred_at),secondary"
        } else {
            "views DESC,value,secondary"
        },
    );
    // Read before the rows, so every event up to dataThrough is counted.
    let data_through = data_through(&state.pool, site).await?;
    // A daily series fills its gaps before the limit applies, so fetch every day.
    let zero_fill = column.name == "date" && secondary.is_none();
    // Otherwise one row past the limit says whether the result was cut short.
    let fetch_limit = if zero_fill { MAX_TIME_ROWS } else { limit + 1 };
    // value, secondary, views, visitors, sessions, bounce rate.
    type Row = (String, Option<String>, i64, i64, i64, Option<f64>);
    let mut rows: Vec<Row> = bind_all(
        sqlx::query_as(&sql)
            .bind(site)
            .bind(start)
            .bind(end)
            .bind(sql_timezone(&timezone))
            .bind(&internal)
            .bind(&property_key),
        &binds,
    )
    .bind(fetch_limit)
    .fetch_all(&state.pool)
    .await?;
    // Days without page views are rows of zeros, so a daily series has every day.
    if zero_fill {
        let seen: std::collections::HashSet<String> =
            rows.iter().map(|row| row.0.clone()).collect();
        let mut day = from;
        while day <= to {
            let value = day.to_string();
            if !seen.contains(&value) {
                rows.push((value, None, 0, 0, 0, sessions.then_some(0.0)));
            }
            day = day.succ_opt().unwrap_or(to + ChronoDuration::days(1));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let truncated = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let rows: Vec<Value> = rows
        .into_iter()
        .map(
            |(value, second, views, visitors, session_count, bounce_rate)| {
                let mut row = json!({"value":value,"visitors":visitors,"sessions":session_count});
                row[if events { "events" } else { "views" }] = json!(views);
                if secondary.is_some() {
                    row["secondary"] = json!(second);
                }
                if let Some(bounce_rate) = bounce_rate {
                    row["bounceRate"] = json!(bounce_rate);
                }
                row
            },
        )
        .collect();
    let started = tracking_start(&state.pool, site, &timezone).await?;
    Ok((
        site,
        json!({
          "siteId":site,"from":from,"to":to,"timezone":timezone,
          "generatedAt":Utc::now(),"dataThrough":data_through,
          "coverage":coverage_json(started, from, to),
          "dimension":dimension,
          "secondaryDimension":secondary.map(|dimension| dimension.name),
          "filters":describe_filters(&filters),
          "propertyKey":(!property_key.is_empty()).then_some(&property_key),
          "rows":rows,"truncated":truncated,
          "definitions":{
            "views":if events { "Not returned: event rows count custom events in events, ranked by that count." } else { "Page views in the row (human unless traffic says otherwise). Unless truncated is true (more rows than limit), rows sum to analytics_summary pageViews for the same dates, filters and stored events (compare dataThrough; events can arrive, or be reclassified as bots, between calls)." },
            "truncated":"True when more rows exist than limit returned. Raise limit (at most 500, or 9175 with a time dimension) or add filters to see more.",
            "secondary":"With secondaryDimension, each row is one pair of values; views and visitors count that pair.",
            "filters":if events { "Only custom events matching every filter are counted." } else { "Only events matching every filter are counted (page views only, except visitors and sessions of a plain time series)." },
            "visitors":if events { "Distinct visitors with a counted custom event in the row." } else { "Distinct visitors with a page view in the row (in a plain time series, with any event), within the traffic view (human by default); a visitor can appear in several rows." },
            "sessions":if events { "Distinct sessions with a counted custom event in the row." } else { "Distinct sessions with a page view in the row, within the traffic view. In a time series without secondaryDimension, visitors and sessions count every event of the bucket in the traffic view, as analytics_summary does for a day, so a daily bucket matches a one-day summary (except with an entry_page, exit_page, entry_source or entry_channel filter, whose sessions are taken over the whole requested range), and a bucket can have visitors but no views." },
            "events":"With event_name or event_property as the dimension, rows count custom events (events) instead of page views, with their visitors and sessions. event_property groups them by the propertyKey property's value ((not set) when absent).",
            "trafficClass":"traffic_class splits rows into human, likely automated and declared bot (use it with traffic all); automation names the heuristic and the network or crawler, such as datacenter: Amazon AWS.",
            "hostname":"hostname is the page URL's host, for a site served on several hosts; to scope a report to part of the site, filter page with starts_with (for example /blog/) or hostname.",
            "channel":"channel classifies each page view by its UTM source and medium and its referrer: Internal (navigation within the site), AI Assistants (chatgpt.com, perplexity.ai, claude.ai, gemini.google.com, copilot.microsoft.com and others), Paid Search, Paid Social and Paid Other (a paid utm_medium such as cpc), Email, Organic Search, Organic Social, Direct, Other Campaign (UTM tags without a recognisable source) and Referral. entry_channel is the channel of the session's first page view within the requested dates: use it for acquisition (a session that began before the range is judged by its first page view in the range). source_name names known platforms (Google for www.google.com and utm_source=google) and otherwise shows the source.",
            "internal":"referrer and source group referrals from the site's own domain, its subdomains, and its configured internal domains as (internal): navigation within the site, not an outside source.",
            "entryPage":"entry_page and exit_page are the first and last page viewed in the event's session within the requested dates, and entry_source the source of that first page view (the session's acquisition source: combine entry_page with entry_source, not source, to see where landings came from). With entry_page, views are all page views of sessions that started on that page, sessions count those sessions, and bounceRate is the percent of them with one page view. Sessions without page views have no entry page and are not counted.",
            "bounceRate":if events { "Present with a session dimension or filter: percent of the row's sessions, among those with a page view in the range, that had exactly one page view." } else { "Present when an entry_page, exit_page, entry_source or entry_channel dimension or filter is used: percent of the row's sessions with a matching page view that had exactly one page view in the range." },
            "timeDimensions":"date (YYYY-MM-DD), week (Monday's date), month (YYYY-MM) and hour (YYYY-MM-DD HH:00 with the UTC offset, so the hour repeated when clocks fall back stays separate) bucket by the site's timezone. The primary dimension decides the order: a time dimension lists rows in time order; any other ranks rows by views here, and by clicks then impressions in search_console_report. date as the primary dimension without a secondaryDimension lists every day of the range, with zeros for days without human events; as a secondaryDimension only days with matching page views appear."
          },
          "evidence":{
            "source":"Slimlytics event store",
            "trafficClass":traffic_name(traffic),
            "eventName":if events { "custom events (not pageview)" } else if series { "pageview for views; all events in the traffic view for visitors and sessions" } else { "pageview" },
            "dateBoundary":"site-local inclusive dates",
            "freshnessField":"dataThrough"
          }
        }),
    ))
}

async fn mcp_search_console_report(
    state: &AppState,
    user: Uuid,
    arguments: &Value,
) -> Result<(Uuid, Value), ApiError> {
    let (site, from, to) = mcp_site_and_range(arguments)?;
    require_site(&state.pool, user, site, false).await?;
    if to < from || (to - from).num_days() > 366 {
        return Err(ApiError::BadRequest("invalid date range".into()));
    }
    let dimension = arguments
        .get("dimension")
        .and_then(Value::as_str)
        .unwrap_or("query");
    let column = find_dimension(SEARCH_CONSOLE_DIMENSIONS, dimension)
        .ok_or_else(|| ApiError::BadRequest("invalid dimension".into()))?;
    let secondary = mcp_secondary_dimension(SEARCH_CONSOLE_DIMENSIONS, arguments, column)?;
    let filters = mcp_filters(SEARCH_CONSOLE_DIMENSIONS, arguments)?;
    // Daily rows return the whole range unless limited.
    let (default_limit, max_limit) = if column.time || secondary.is_some_and(|d| d.time) {
        (MAX_TIME_ROWS, MAX_TIME_ROWS)
    } else {
        (100, 500)
    };
    let limit = arguments
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(default_limit)
        .clamp(1, max_limit);
    let mut next = 4;
    let (conditions, binds) = filter_conditions(&filters, &mut next);
    let sql = format!(
        "SELECT ({})::text,({})::text,sum(clicks)::float8,sum(impressions)::float8,
         CASE WHEN sum(impressions)=0 THEN 0 ELSE sum(clicks)/sum(impressions) END::float8,
         CASE WHEN sum(impressions)=0 THEN 0 ELSE sum(position*impressions)/sum(impressions) END::float8
         FROM search_console_metrics WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3{conditions}
         GROUP BY 1,2 ORDER BY {order} LIMIT ${next}",
        column.sql,
        secondary.map_or("NULL", |dimension| dimension.sql),
        order = if column.time {
            "1,sum(clicks) DESC,2"
        } else {
            "sum(clicks) DESC,sum(impressions) DESC,1,2"
        },
    );
    // One row past the limit says whether the result was cut short.
    let mut rows: Vec<(String, Option<String>, f64, f64, f64, f64)> =
        bind_all(sqlx::query_as(&sql).bind(site).bind(from).bind(to), &binds)
            .bind(limit + 1)
            .fetch_all(&state.pool)
            .await?;
    let truncated = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let status = search_report_status(
        state,
        site,
        SearchProvider::Google,
        dimension,
        (from, to),
        !rows.is_empty(),
        // Filters explain an empty result only when unfiltered rows exist for the dates.
        !filters.is_empty() && rows.is_empty() && {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM search_console_metrics
                 WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3)",
            )
            .bind(site)
            .bind(from)
            .bind(to)
            .fetch_one(&state.pool)
            .await?
        },
    )
    .await?;
    let mut report = json!({
      "siteId":site,"from":from,"to":to,"dimension":dimension,
      "generatedAt":Utc::now(),"dataThrough":status["lastSyncedAt"],
      "secondaryDimension":secondary.map(|dimension| dimension.name),
      "filters":describe_filters(&filters),
      "truncated":truncated,
      "rows":rows.into_iter().map(|row| {
        let mut value = json!({
          "value":row.0,"clicks":row.2,"impressions":row.3,"ctr":row.4,"position":row.5
        });
        if secondary.is_some() {
          value["secondary"] = json!(row.1);
        }
        value
      }).collect::<Vec<_>>(),
      "evidence":{"source":"Google Search Console cached sync","freshnessField":"dataThrough"}
    });
    merge_json(&mut report, status);
    Ok((site, report))
}

async fn mcp_bing_webmaster_report(
    state: &AppState,
    user: Uuid,
    arguments: &Value,
) -> Result<(Uuid, Value), ApiError> {
    let (site, from, to) = mcp_site_and_range(arguments)?;
    require_site(&state.pool, user, site, false).await?;
    let dimension = arguments
        .get("dimension")
        .and_then(Value::as_str)
        .unwrap_or("query");
    let limit = arguments
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(100)
        .clamp(1, 500);
    let rows = bing_rows(&state.pool, site, from, to, dimension, limit).await?;
    let status = search_report_status(
        state,
        site,
        SearchProvider::Bing,
        dimension,
        (from, to),
        !rows.is_empty(),
        false,
    )
    .await?;
    let mut report = json!({
      "siteId":site,"from":from,"to":to,"dimension":dimension,
      "generatedAt":Utc::now(),"dataThrough":status["lastSyncedAt"],"rows":rows,
      "evidence":{"source":"Bing Webmaster Tools cached sync","freshnessField":"dataThrough"}
    });
    merge_json(&mut report, status);
    Ok((site, report))
}

/// Adds `extra`'s fields to the `target` object, replacing any with the same name.
fn merge_json(target: &mut Value, extra: Value) {
    if let (Some(target), Value::Object(extra)) = (target.as_object_mut(), extra) {
        target.extend(extra);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchProvider {
    Google,
    Bing,
}

/// Why a cached search report has the rows it has: `status` and a `statusMessage` that says
/// what to do next, the connected property, the last sync and its error, and the dates the
/// cache holds. Lets an agent tell "not connected" or "not synced yet" from "no searches".
async fn search_report_status(
    state: &AppState,
    site: Uuid,
    provider: SearchProvider,
    dimension: &str,
    (from, to): (NaiveDate, NaiveDate),
    has_rows: bool,
    filtered: bool,
) -> Result<Value, ApiError> {
    type StatusRow = (
        bool,
        Option<String>,
        Option<DateTime<Utc>>,
        Option<String>,
        Option<String>,
        Option<NaiveDate>,
        Option<NaiveDate>,
    );
    // Bing keeps query, page, and daily total rows in separate date buckets, so the cached
    // dates are those of the report's own kind.
    let kind = match (provider, dimension) {
        (SearchProvider::Bing, "query" | "page") => dimension,
        _ => "total",
    };
    // The cached dates come from the metrics themselves: Google metrics outlive a deleted
    // connection.
    let (name, configured, property_field, tab, sql) = match provider {
        SearchProvider::Google => (
            "Google Search Console",
            state.search_console.is_some(),
            "propertyUrl",
            "search",
            "SELECT i.site_id IS NOT NULL,i.property_url,i.last_synced_at,i.last_error,NULL::text,
               (SELECT min(metric_date) FROM search_console_metrics m WHERE m.site_id=$1),
               (SELECT max(metric_date) FROM search_console_metrics m WHERE m.site_id=$1)
             FROM (SELECT 1) one
             LEFT JOIN search_console_integrations i ON i.site_id=$1",
        ),
        SearchProvider::Bing => (
            "Bing Webmaster Tools",
            state.bing.is_some(),
            "siteUrl",
            "bing",
            "SELECT i.site_id IS NOT NULL,i.site_url,i.last_synced_at,i.last_error,i.auth_kind,
               (SELECT min(metric_date) FROM bing_webmaster_metrics m
                WHERE m.site_id=$1 AND m.kind=$2),
               (SELECT max(metric_date) FROM bing_webmaster_metrics m
                WHERE m.site_id=$1 AND m.kind=$2)
             FROM (SELECT 1) one
             LEFT JOIN bing_webmaster_integrations i ON i.site_id=$1",
        ),
    };
    let query = sqlx::query_as(sql).bind(site);
    let query = match provider {
        SearchProvider::Bing => query.bind(kind),
        SearchProvider::Google => query,
    };
    let (connected, property, last_synced_at, last_error, auth_kind, cached_from, cached_through): StatusRow =
        query.fetch_one(&state.pool).await?;
    // A Bing connection made with OAuth cannot sync once the OAuth client is removed, even
    // while API-key connections still can.
    let oauth_missing = auth_kind.as_deref() == Some("oauth")
        && state
            .bing
            .as_ref()
            .is_some_and(|config| config.oauth.is_none());
    let status = integration_status(
        configured && !oauth_missing,
        connected,
        property.is_some(),
        last_synced_at.is_some(),
        last_error.is_some(),
    );
    let dashboard = format!("{}/app/{site}/{tab}", state.public_url);
    let cached = cached_from.zip(cached_through);
    let message = match status {
        IntegrationStatus::NotConfigured if oauth_missing => format!(
            "This site's {name} connection signed in with Microsoft, which this Slimlytics deployment no longer supports, so it cannot sync. Rows below, if any, were cached before. Reconnect with an API key in the Slimlytics dashboard: {dashboard}"
        ),
        IntegrationStatus::NotConfigured => format!(
            "{name} is not set up on this Slimlytics deployment, so no search data syncs. Rows below, if any, were cached before. The deployment's operator must add its credentials."
        ),
        IntegrationStatus::NotConnected if cached.is_some() => format!(
            "{name} is no longer connected for this site; rows below, if any, were cached while it was. Reconnect it in the Slimlytics dashboard: {dashboard}"
        ),
        IntegrationStatus::NotConnected => format!(
            "{name} is not connected for this site. Connect it in the Slimlytics dashboard: {dashboard}"
        ),
        IntegrationStatus::NoProperty => format!(
            "{name} is connected, but no verified property matches this site's domain yet.{} Add and verify it in the Slimlytics dashboard: {dashboard}",
            if cached.is_some() { " Rows below, if any, were cached under an earlier connection." } else { "" }
        ),
        IntegrationStatus::SyncPending => format!(
            "{name} is connected; its first sync has not finished. Rows below, if any, are from an earlier connection. Try again later."
        ),
        IntegrationStatus::Error => format!(
            "The last {name} sync failed: {}. Rows below come from earlier syncs, if any. Reconnect in the Slimlytics dashboard if this persists: {dashboard}",
            last_error.as_deref().unwrap_or("unknown error")
        ),
        IntegrationStatus::Ok if has_rows => format!("Synced from {name}."),
        IntegrationStatus::Ok if filtered => format!(
            "Synced from {name}; no cached rows for these dates match the filters."
        ),
        IntegrationStatus::Ok => match cached {
            None if provider == SearchProvider::Bing => format!(
                "Synced, but {name} has returned no {} rows for this site yet. New sites can take a few days to report.",
                if kind == "total" { "daily total" } else { kind }
            ),
            None => format!(
                "No {name} rows are cached for this property yet. Syncs fetch recent weeks, and new properties can take a few days to report; sync these dates from the Slimlytics dashboard if they should have data: {dashboard}"
            ),
            Some((first, last)) if to < first || from > last => format!(
                "No cached rows for these dates: cached {name} data covers {first} to {last}. Search data arrives two to three days late."
            ),
            Some(_) => format!(
                "No cached {name} rows for these dates (cached data covers {first} to {last}).",
                first = cached_from.unwrap_or_default(),
                last = cached_through.unwrap_or_default()
            ),
        },
    };
    Ok(json!({
        "status":status.as_str(),
        "statusMessage":message,
        property_field:property,
        "lastSyncedAt":last_synced_at,
        "lastError":last_error,
        "cachedRange":cached.map(|(first, last)| json!({"from":first,"through":last})),
    }))
}

// Only schema-defined names are safe, including when reading pre-redaction rows.
fn redacted_tool(action: &str, input: &Value) -> (&'static str, Value) {
    static TOOLS: std::sync::LazyLock<Vec<Value>> = std::sync::LazyLock::new(|| {
        let mut tools = mcp_tools().as_array().unwrap().clone();
        tools.extend(intelligence::mcp_tools());
        tools
    });
    let Some(tool) = TOOLS.iter().find(|tool| tool["name"] == action) else {
        return ("unknown_tool", json!({}));
    };
    let mut names = json!({});
    if let Some(properties) = tool["inputSchema"]["properties"].as_object() {
        for key in properties.keys().filter(|key| input.get(key).is_some()) {
            names[key] = Value::Null;
        }
    }
    (tool["name"].as_str().unwrap(), names)
}

async fn record_agent_audit(
    state: &AppState,
    principal: &AgentUser,
    site: Option<Uuid>,
    action: &str,
    request_id: Option<&str>,
    input: &Value,
    outcome: &str,
) {
    let (action, names) = redacted_tool(action, input);
    write_agent_audit(
        &state.pool,
        AgentAudit {
            user_id: principal.user_id,
            api_token_id: principal.api_token_id,
            site,
            action,
            request_id,
            input: &names,
            outcome,
        },
    )
    .await;
}

/// Keeps a site-limited key's tool call inside its sites. Cross-site tools without an explicit
/// `siteIds` are narrowed to the key's sites; any other site answers like a missing one.
/// Malformed IDs are left for the tool to reject.
fn mcp_site_boundary(
    principal: &AgentUser,
    name: &str,
    arguments: &mut Value,
) -> Result<(), (Option<Uuid>, ApiError)> {
    let Some(allowed) = &principal.site_ids else {
        return Ok(());
    };
    if name == "setup_site" {
        return Err((None, ApiError::Forbidden));
    }
    if let Some(site) = arguments
        .get("siteId")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
    {
        if !principal.permits_site(site) {
            return Err((Some(site), ApiError::NotFound));
        }
    }
    if intelligence::is_tool(name) {
        match arguments.get("siteIds") {
            None => {
                if let Some(object) = arguments.as_object_mut() {
                    object.insert("siteIds".into(), json!(allowed));
                }
            }
            Some(Value::Array(ids)) => {
                let outside = ids
                    .iter()
                    .filter_map(|id| id.as_str().and_then(|id| Uuid::parse_str(id).ok()))
                    .find(|id| !principal.permits_site(*id));
                if let Some(site) = outside {
                    return Err((Some(site), ApiError::NotFound));
                }
            }
            Some(_) => {}
        }
    }
    Ok(())
}

struct AgentAudit<'a> {
    user_id: Uuid,
    api_token_id: Option<Uuid>,
    site: Option<Uuid>,
    action: &'a str,
    request_id: Option<&'a str>,
    input: &'a Value,
    outcome: &'a str,
}

/// Best effort: an audit failure is logged and never fails the request. A site ID that does
/// not exist (a probe) is recorded as no site rather than breaking the foreign key.
async fn write_agent_audit(pool: &PgPool, record: AgentAudit<'_>) {
    if let Err(error) = sqlx::query(
        "INSERT INTO agent_audit_log(
           user_id,api_token_id,site_id,action,request_id,input,outcome
         ) VALUES($1,$2,(SELECT site_id FROM site_memberships WHERE site_id=$3 AND user_id=$1),$4,$5,$6,$7)",
    )
    .bind(record.user_id)
    .bind(record.api_token_id)
    .bind(record.site)
    .bind(record.action)
    .bind(record.request_id.and_then(|id| Uuid::parse_str(id).ok()).map(|id| id.to_string()))
    .bind(record.input)
    .bind(record.outcome)
    .execute(pool)
    .await
    {
        tracing::warn!(%error, action = record.action, "failed to write agent audit record");
    }
}

fn request_id(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
}

async fn mcp_challenge(State(state): State<AppState>, mut response: Response) -> Response {
    if response.status() == StatusCode::UNAUTHORIZED {
        if let Ok(value) = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/api/mcp\"",
            state.public_url
        )
        .parse()
        {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
    }
    response
}
async fn mcp(
    State(state): State<AppState>,
    principal: AgentUser,
    headers: HeaderMap,
    Json(request): Json<McpRequest>,
) -> Result<Response, ApiError> {
    if headers.get(header::ORIGIN).is_some_and(|origin| {
        origin
            .to_str()
            .map_or(true, |value| value != state.public_url.as_str())
    }) {
        return Err(ApiError::Forbidden);
    }
    if request.jsonrpc != "2.0" {
        return Ok(Json(mcp_protocol_error(
            request.id,
            -32600,
            "Invalid JSON-RPC request",
        ))
        .into_response());
    }
    if request.method == "initialize" {
        let protocol = match request
            .params
            .get("protocolVersion")
            .and_then(Value::as_str)
        {
            Some("2025-03-26") => "2025-03-26",
            Some("2025-06-18") => "2025-06-18",
            _ => "2025-11-25",
        };
        return Ok(Json(mcp_response(
            request.id,
            json!({
              "protocolVersion":protocol,
              "capabilities":{"tools":{"listChanged":false}},
              "serverInfo":{
                "name":"slimlytics","title":"Slimlytics Analytics","version":"1.0.0",
                "description":"Deterministic privacy-minded web and marketing analytics."
              },
              "instructions":"For website installation call setup_site with name, domain and optional serverType (caddy, nginx, apache). Install returned first-party proxy routes and snippet in the website, then verify both URLs and that a page view arrived (dataThrough advances; a visit from an automated browser such as Playwright is recorded as bot traffic and is left out of visitor counts, so check from a normal browser). Preserve consent, DNT and GPC. Repeated setup reuses the domain. To track signups, purchases or other conversions call create_goal with an event name, send that event from the website as the returned instrumentation shows, then read conversions_report. Use explicit site IDs and inclusive date ranges for analytics; report dataThrough and evidence."
            }),
        )).into_response());
    }
    if request.method == "notifications/initialized" {
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    if request.method == "ping" {
        return Ok(Json(mcp_response(request.id, json!({}))).into_response());
    }
    if request.method == "tools/list" {
        let mut tools = mcp_tools();
        if let Some(list) = tools.as_array_mut() {
            list.extend(intelligence::mcp_tools());
        }
        return Ok(Json(mcp_response(request.id, json!({"tools":tools}))).into_response());
    }
    if request.method != "tools/call" {
        return Ok(
            Json(mcp_protocol_error(request.id, -32601, "Method not found")).into_response(),
        );
    }
    let name = request
        .params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::BadRequest("tool name is required".into()))?;
    let arguments = request
        .params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let request_id = headers
        .get("x-request-id")
        .and_then(|value| value.to_str().ok());
    let scope = match name {
        "setup_site" => "sites:write",
        "tracking_setup" | "list_sites" => SITES_READ,
        "create_goal" | "delete_goal" => ANALYTICS_WRITE,
        _ => ANALYTICS_READ,
    };
    if let Err(error) = principal.require(scope) {
        record_agent_audit(
            &state, &principal, None, name, request_id, &arguments, "denied",
        )
        .await;
        return Err(error);
    }
    let mut arguments = arguments;
    if let Err((site, error)) = mcp_site_boundary(&principal, name, &mut arguments) {
        record_agent_audit(
            &state, &principal, site, name, request_id, &arguments, "denied",
        )
        .await;
        let response = mcp_tool_result(json!({"error":error.to_string()}), true);
        return Ok(Json(mcp_response(request.id, response)).into_response());
    }
    let arguments = arguments;
    let result: Result<(Option<Uuid>, Value), ApiError> = async {
        match name {
            "setup_site" => {
                if arguments.get("serverType").is_some_and(|value| {
                    !matches!(value.as_str(), Some("caddy" | "nginx" | "apache"))
                }) {
                    return Err(ApiError::BadRequest("invalid serverType".into()));
                }
                let input: SiteInput = serde_json::from_value(arguments.clone())
                    .map_err(|_| ApiError::BadRequest("invalid site input".into()))?;
                let (_, Json(ensured)) = ensure_site(
                    State(state.clone()),
                    CurrentUser(principal.user_id),
                    Json(input),
                )
                .await?;
                let mut site = ensured.site;
                require_site(&state.pool, principal.user_id, site.id, true).await?;
                if let Some(server) = arguments.get("serverType").and_then(Value::as_str) {
                    let Json(updated) = update_anti_adblock(
                        State(state.clone()),
                        CurrentUser(principal.user_id),
                        Path(site.id),
                        Json(AntiAdblockInput {
                            server_type: server.into(),
                            js_path: site.anti_adblock_js_path.clone(),
                            beacon_path: site.anti_adblock_beacon_path.clone(),
                        }),
                    )
                    .await?;
                    site = updated;
                }
                // The proxy key is only returned for a site this call just created; a reused
                // site's key stays in the dashboard.
                let reveal = if ensured.created {
                    tracking_setup::ProxyKey::Include
                } else {
                    tracking_setup::ProxyKey::Redact
                };
                let setup = tracking_setup::tracking_setup(&site, &state.public_url, reveal)
                    .map_err(|_| ApiError::Internal)?;
                Ok((
                    Some(site.id),
                    json!({"created":ensured.created,"setup":setup}),
                ))
            }
            "tracking_setup" => {
                let id = Uuid::parse_str(mcp_argument(&arguments, "siteId")?)
                    .map_err(|_| ApiError::BadRequest("invalid siteId".into()))?;
                require_site(&state.pool, principal.user_id, id, false).await?;
                let site = fetch_site(&state.pool, id).await?;
                Ok((
                    Some(id),
                    serde_json::to_value(
                        tracking_setup::tracking_setup(
                            &site,
                            &state.public_url,
                            tracking_setup::ProxyKey::Redact,
                        )
                        .map_err(|_| ApiError::Internal)?,
                    )
                    .map_err(|_| ApiError::Internal)?,
                ))
            }
            "list_sites" => {
                principal.require(SITES_READ)?;
                // When tracking began is analytics data: only for tokens that may read it.
                let analytics = principal.require(ANALYTICS_READ).is_ok();
                type SiteRow = (
                    Uuid,
                    String,
                    String,
                    String,
                    i32,
                    Option<DateTime<Utc>>,
                    Vec<String>,
                    Vec<String>,
                );
                let sites: Vec<SiteRow> = sqlx::query_as(
                    "SELECT s.id,s.name,s.domain,s.timezone,s.retention_days,
                   CASE WHEN $2 THEN (SELECT min(occurred_at) FROM events e WHERE e.site_id=s.id) END,
                   s.internal_domains,s.excluded_paths
                 FROM sites s
                 JOIN site_memberships m ON m.site_id=s.id
                 WHERE m.user_id=$1 AND ($3::uuid[] IS NULL OR s.id=ANY($3))
                 ORDER BY s.created_at",
                )
                .bind(principal.user_id)
                .bind(analytics)
                .bind(&principal.site_ids)
                .fetch_all(&state.pool)
                .await?;
                Ok((
                    None,
                    json!({"sites":sites.into_iter().map(|row|json!({
                  "id":row.0,"name":row.1,"domain":row.2,"timezone":row.3,
                  "retentionDays":row.4,"trackingStartedAt":row.5,"internalDomains":row.6,
                  "excludedPaths":row.7
                })).collect::<Vec<_>>(),"generatedAt":Utc::now(),
                "definitions":{
                  "excludedPaths":"Path patterns (* matches any characters) whose events the site never collects, such as /admin-* or /app/*.",
                  "internalDomains":"Extra hosts whose referrals count as navigation within the site, besides its domain and subdomains; reports group them as (internal).",
                  "trackingStartedAt":"Earliest retained event for the site; ranges before it have no data. Null when no events are retained, or when the token lacks analytics:read."
                }}),
                ))
            }
            "analytics_summary" => mcp_analytics_summary(&state, principal.user_id, &arguments)
                .await
                .map(|(site, value)| (Some(site), value)),
            "dimension_report" => mcp_dimension_report(&state, principal.user_id, &arguments)
                .await
                .map(|(site, value)| (Some(site), value)),
            "search_console_report" => {
                principal.require("integrations:read")?;
                mcp_search_console_report(&state, principal.user_id, &arguments)
                    .await
                    .map(|(site, value)| (Some(site), value))
            }
            "bing_webmaster_report" => {
                principal.require("integrations:read")?;
                mcp_bing_webmaster_report(&state, principal.user_id, &arguments)
                    .await
                    .map(|(site, value)| (Some(site), value))
            }
            "list_goals" => {
                let site = mcp_site(&arguments)?;
                require_site(&state.pool, principal.user_id, site, false).await?;
                let goals = goal_stats(&state.pool, site, None).await?;
                Ok((
                    Some(site),
                    json!({"siteId":site,"goals":goals,"generatedAt":Utc::now()}),
                ))
            }
            "create_goal" => {
                let site = mcp_site(&arguments)?;
                require_site(&state.pool, principal.user_id, site, true).await?;
                let input: GoalInput = serde_json::from_value(json!({
                    "name":arguments.get("name").cloned().unwrap_or(Value::Null),
                    "eventName":arguments.get("eventName").cloned().unwrap_or(Value::Null),
                    "pathPattern":arguments.get("pathPattern").cloned().unwrap_or(Value::Null)
                }))
                .map_err(|_| ApiError::BadRequest("name and eventName are required".into()))?;
                let definition =
                    validate_goal(input).map_err(|message| ApiError::BadRequest(message.into()))?;
                let (goal, created) = ensure_goal(&state.pool, site, definition).await?;
                let instrumentation = goal_instrumentation(&goal, &state.public_url);
                Ok((
                    Some(site),
                    json!({"created":created,"goal":goal,"instrumentation":instrumentation}),
                ))
            }
            "delete_goal" => {
                let site = mcp_site(&arguments)?;
                let goal = Uuid::parse_str(mcp_argument(&arguments, "goalId")?)
                    .map_err(|_| ApiError::BadRequest("invalid goalId".into()))?;
                require_site(&state.pool, principal.user_id, site, true).await?;
                let deleted = remove_goal(&state.pool, site, goal).await?;
                Ok((Some(site), json!({"deleted":deleted,"goalId":goal})))
            }
            "conversions_report" => {
                let (site, from, to) = mcp_site_and_range(&arguments)?;
                require_site(&state.pool, principal.user_id, site, false).await?;
                // A supplied filter must be well formed: silently ignoring it would report
                // every goal as if it were the requested one.
                let goal = match arguments.get("goalId") {
                    None => None,
                    Some(value) => Some(
                        value
                            .as_str()
                            .and_then(|id| Uuid::parse_str(id).ok())
                            .ok_or_else(|| ApiError::BadRequest("invalid goalId".into()))?,
                    ),
                };
                let limit = match arguments.get("limit") {
                    None => 50,
                    Some(value) => value
                        .as_i64()
                        .filter(|limit| (0..=500).contains(limit))
                        .ok_or_else(|| {
                            ApiError::BadRequest("limit must be an integer from 0 to 500".into())
                        })?,
                };
                conversions_report(&state.pool, site, from, to, goal, limit)
                    .await
                    .map(|value| (Some(site), value))
            }
            "marketing_brief" => {
                let site = Uuid::parse_str(mcp_argument(&arguments, "siteId")?)
                    .map_err(|_| ApiError::BadRequest("invalid siteId".into()))?;
                require_site(&state.pool, principal.user_id, site, false).await?;
                let days = arguments
                    .get("days")
                    .and_then(Value::as_i64)
                    .unwrap_or(7)
                    .clamp(1, 90);
                build_marketing_brief(&state.pool, site, days)
                    .await
                    .map(|value| (Some(site), value))
                    .map_err(ApiError::Database)
            }
            name if intelligence::is_tool(name) => {
                intelligence::run(&state, principal.user_id, name, &arguments)
                    .await
                    .map(|value| (None, value))
            }
            _ => Err(ApiError::BadRequest("unknown tool".into())),
        }
    }
    .await;
    let response = match result {
        Ok((site, data)) => {
            record_agent_audit(
                &state, &principal, site, name, request_id, &arguments, "success",
            )
            .await;
            mcp_tool_result(data, false)
        }
        Err(error) => {
            record_agent_audit(
                &state, &principal, None, name, request_id, &arguments, "error",
            )
            .await;
            mcp_tool_result(json!({"error":error.to_string()}), true)
        }
    };
    Ok(Json(mcp_response(request.id, response)).into_response())
}
async fn visitor_timeline(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, visitor)): Path<(Uuid, String)>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let rows:Vec<(Uuid,DateTime<Utc>,String,String,Value)>=sqlx::query_as("SELECT id,occurred_at,event_name,path,properties FROM events WHERE site_id=$1 AND visitor_id=$2 ORDER BY occurred_at DESC LIMIT 500").bind(site).bind(visitor).fetch_all(&s.pool).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| json!({"id":r.0,"occurred_at":r.1,"name":r.2,"path":r.3,"properties":r.4}))
            .collect(),
    ))
}
async fn list_visitors(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    type VisitorRow = (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        DateTime<Utc>,
        i64,
    );
    let rows: Vec<VisitorRow> = sqlx::query_as(
        "WITH top_visitors AS ( \
           SELECT visitor_id, max(occurred_at) last_seen \
           FROM events \
           WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND traffic_class='human' \
           GROUP BY visitor_id \
           ORDER BY last_seen DESC \
           LIMIT 500 \
         ) \
         SELECT e.visitor_id, max(e.country_code)::text, max(e.region), max(e.city), \
           max(e.device_type), max(e.browser), \
           (array_agg(e.path ORDER BY e.occurred_at DESC))[1], tv.last_seen, \
           count(DISTINCT e.session_id) \
         FROM top_visitors tv \
         JOIN events e ON e.site_id=$1 AND e.visitor_id=tv.visitor_id \
           AND e.occurred_at >= $2 AND e.occurred_at < $3 AND e.traffic_class='human' \
         GROUP BY e.visitor_id, tv.last_seen \
         ORDER BY tv.last_seen DESC",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                json!({
                    "id": row.0,
                    "country": row.1.unwrap_or_else(|| "Unknown".into()),
                    "region": row.2,
                    "city": row.3,
                    "device": row.4,
                    "browser": row.5,
                    "page": row.6,
                    "lastSeen": row.7,
                    "sessions": row.8
                })
            })
            .collect(),
    ))
}
async fn custom_events(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<EventsQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    type EventRow = (
        Uuid,
        DateTime<Utc>,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT id,occurred_at,event_name,path,visitor_id,country_code::text,referrer_host \
         FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 \
           AND ($4::text IS NULL OR event_name=$4) \
         ORDER BY occurred_at DESC LIMIT 500",
    )
    .bind(site)
    .bind(a)
    .bind(b)
    .bind(q.name.as_deref().filter(|name| !name.is_empty()))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                json!({
                    "id": row.0,
                    "timestamp": row.1,
                    "type": row.2,
                    "page": row.3,
                    "visitorId": row.4,
                    "country": row.5,
                    "referrer": row.6
                })
            })
            .collect(),
    ))
}
async fn list_goals(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<GoalsQuery>,
) -> Result<Json<Vec<GoalWithStats>>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let range = match (q.from, q.to) {
        (Some(from), Some(to)) => {
            let ((a, b, _), _) = bounds(&s.pool, site, from, to).await?;
            Some((a, b))
        }
        (None, None) => None,
        _ => {
            return Err(ApiError::BadRequest(
                "from and to must be given together".into(),
            ))
        }
    };
    Ok(Json(goal_stats(&s.pool, site, range).await?))
}

/// Goals with conversions and conversion rate (percent of human visitors who converted),
/// within `range` or over all retained events.
async fn goal_stats(
    pool: &PgPool,
    site: Uuid,
    range: Option<(DateTime<Utc>, DateTime<Utc>)>,
) -> Result<Vec<GoalWithStats>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT g.id,g.site_id,g.name,g.event_name,g.path_pattern,g.created_at, \
           COALESCE(c.conversions,0)::bigint conversions, \
           COALESCE(100.0*c.converters/NULLIF(v.visitors,0),0)::float8 conversion_rate \
         FROM goals g \
         LEFT JOIN ( \
           SELECT gc.goal_id,count(*) conversions,count(DISTINCT gc.visitor_id) converters \
           FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
           WHERE gc.site_id=$1 AND e.traffic_class='human' \
             AND ($2::timestamptz IS NULL OR gc.occurred_at >= $2) \
             AND ($3::timestamptz IS NULL OR gc.occurred_at < $3) \
           GROUP BY gc.goal_id \
         ) c ON c.goal_id=g.id \
         CROSS JOIN ( \
           SELECT count(DISTINCT visitor_id) visitors FROM events \
           WHERE site_id=$1 AND traffic_class='human' \
             AND ($2::timestamptz IS NULL OR occurred_at >= $2) \
             AND ($3::timestamptz IS NULL OR occurred_at < $3) \
         ) v \
         WHERE g.site_id=$1 ORDER BY g.created_at",
    )
    .bind(site)
    .bind(range.map(|r| r.0))
    .bind(range.map(|r| r.1))
    .fetch_all(pool)
    .await?)
}

async fn create_goal(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(i): Json<GoalInput>,
) -> Result<impl IntoResponse, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let goal = validate_goal(i).map_err(|message| ApiError::BadRequest(message.into()))?;
    let mut tx = s.pool.begin().await?;
    lock_site_goals(&mut tx, site, false).await?;
    let goal:Goal=sqlx::query_as("INSERT INTO goals(site_id,name,event_name,path_pattern) VALUES($1,$2,$3,$4) RETURNING id,site_id,name,event_name,path_pattern,created_at").bind(site).bind(goal.name).bind(goal.event_name).bind(goal.path_pattern).fetch_one(&mut *tx).await.map_err(map_conflict)?;
    backfill_goal(&mut tx, &goal).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(goal)))
}

/// Creates the goal, or returns the site's goal with the same name when its definition
/// matches, so an agent can safely repeat the call. The boolean is true when it was created.
async fn ensure_goal(
    pool: &PgPool,
    site: Uuid,
    goal: GoalDefinition,
) -> Result<(Goal, bool), ApiError> {
    let mut tx = pool.begin().await?;
    // Exclusive per-site lock: concurrent creates, deletes and ingestion wait, so the insert,
    // the backfill, and the existence check below all see a stable set of goals and events.
    lock_site_goals(&mut tx, site, false).await?;
    let created: Option<Goal> = sqlx::query_as(
        "INSERT INTO goals(site_id,name,event_name,path_pattern) VALUES($1,$2,$3,$4) \
         ON CONFLICT (site_id,name) DO NOTHING \
         RETURNING id,site_id,name,event_name,path_pattern,created_at",
    )
    .bind(site)
    .bind(&goal.name)
    .bind(&goal.event_name)
    .bind(&goal.path_pattern)
    .fetch_optional(&mut *tx)
    .await?;
    let (existing, created) = match created {
        Some(goal) => (goal, true),
        None => (
            sqlx::query_as(
                "SELECT id,site_id,name,event_name,path_pattern,created_at FROM goals \
                 WHERE site_id=$1 AND name=$2",
            )
            .bind(site)
            .bind(&goal.name)
            .fetch_optional(&mut *tx)
            .await?
            // Deleted between the insert and this read; the caller can retry.
            .ok_or_else(|| ApiError::BadRequest("goal changed concurrently; retry".into()))?,
            false,
        ),
    };
    if existing.event_name != goal.event_name || existing.path_pattern != goal.path_pattern {
        return Err(ApiError::BadRequest(format!(
            "a goal named \"{}\" already exists for event \"{}\"{}; delete it or choose another name",
            existing.name,
            existing.event_name,
            existing
                .path_pattern
                .as_deref()
                .map(|pattern| format!(" on paths like \"{pattern}\""))
                .unwrap_or_default()
        )));
    }
    if created {
        backfill_goal(&mut tx, &existing).await?;
    }
    tx.commit().await?;
    Ok((existing, created))
}

/// Records completions for retained events that already match a goal. Collection only
/// completes goals that exist when an event arrives, so without this a goal on an existing
/// event or page would start at zero. Safe to repeat: completions are unique per event.
async fn backfill_goal(tx: &mut Transaction<'_, Postgres>, goal: &Goal) -> Result<u64, ApiError> {
    Ok(sqlx::query(
        "INSERT INTO goal_completions(goal_id,event_id,site_id,visitor_id,occurred_at) \
         SELECT $1,e.id,e.site_id,e.visitor_id,e.occurred_at FROM events e \
         WHERE e.site_id=$2 AND e.event_name=$3 AND ($4::text IS NULL OR e.path LIKE $4) \
         ON CONFLICT DO NOTHING",
    )
    .bind(goal.id)
    .bind(goal.site_id)
    .bind(&goal.event_name)
    .bind(&goal.path_pattern)
    .execute(&mut **tx)
    .await?
    .rows_affected())
}

async fn conversions(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<ConversionsQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(
        conversions_report(
            &s.pool,
            site,
            q.from,
            q.to,
            q.goal_id,
            q.limit.unwrap_or(50),
        )
        .await?,
    ))
}

/// Conversions for each goal over site-local inclusive dates: totals with the preceding
/// period, daily rows, first-touch sources, and the most recent conversions.
async fn conversions_report(
    pool: &PgPool,
    site: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    goal: Option<Uuid>,
    limit: i64,
) -> Result<Value, ApiError> {
    let ((start, end, prior), timezone) = bounds(pool, site, from, to).await?;
    let limit = limit.clamp(0, 500);
    let internal = internal_referrer_hosts(pool, site).await?;
    let goals: Vec<Goal> = sqlx::query_as(
        "SELECT id,site_id,name,event_name,path_pattern,created_at FROM goals \
         WHERE site_id=$1 AND ($2::uuid IS NULL OR id=$2) ORDER BY created_at",
    )
    .bind(site)
    .bind(goal)
    .fetch_all(pool)
    .await?;
    if goal.is_some() && goals.is_empty() {
        return Err(ApiError::NotFound);
    }
    let visitors = |a: DateTime<Utc>, b: DateTime<Utc>| {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(DISTINCT visitor_id) FROM events \
             WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 AND traffic_class='human'",
        )
        .bind(site)
        .bind(a)
        .bind(b)
        .fetch_one(pool)
    };
    let totals = |a: DateTime<Utc>, b: DateTime<Utc>| {
        sqlx::query_as::<_, (Uuid, i64, i64)>(
            "SELECT gc.goal_id,count(*)::bigint,count(DISTINCT gc.visitor_id)::bigint \
             FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
             WHERE gc.site_id=$1 AND gc.occurred_at >= $2 AND gc.occurred_at < $3 \
               AND e.traffic_class='human' GROUP BY gc.goal_id",
        )
        .bind(site)
        .bind(a)
        .bind(b)
        .fetch_all(pool)
    };
    let daily_fut = sqlx::query_as::<_, (Uuid, NaiveDate, i64, i64)>(
        "SELECT gc.goal_id,(gc.occurred_at AT TIME ZONE $4)::date local_day, \
           count(*)::bigint,count(DISTINCT gc.visitor_id)::bigint \
         FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
         WHERE gc.site_id=$1 AND gc.occurred_at >= $2 AND gc.occurred_at < $3 \
           AND e.traffic_class='human' GROUP BY 1,2",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .bind(&timezone)
    .fetch_all(pool);
    // A converter's source is their earliest retained human event (first touch): a signup
    // event itself rarely carries the original referrer. It is not limited to the range, so
    // a visit that began before local midnight keeps its source.
    // Its channel and landing page come from the same first event; `channel` is the channel
    // SQL with the site's internal hosts at the query's own placeholder.
    let first_touch = |channel: &str| {
        format!(
            "first_touch AS ( \
               SELECT DISTINCT ON(visitor_id) visitor_id, \
                 COALESCE(utm_source,referrer_host,'(direct)') source, \
                 COALESCE(utm_medium,'(none)') medium, \
                 COALESCE(utm_campaign,'(none)') campaign, \
                 {channel} channel, path landing_page \
               FROM events WHERE site_id=$1 AND occurred_at < $3 \
                 AND traffic_class='human' \
                 AND visitor_id IN (SELECT visitor_id FROM conv) \
               ORDER BY visitor_id,occurred_at,id)"
        )
    };
    let first_touch_sources = first_touch(CHANNEL_SQL_AT_4);
    let first_touch_recent = first_touch(CHANNEL_SQL_AT_6);
    let sources_sql = format!(
        "WITH conv AS ( \
           SELECT gc.goal_id,gc.visitor_id,count(*) n \
           FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
           WHERE gc.site_id=$1 AND gc.occurred_at >= $2 AND gc.occurred_at < $3 \
             AND e.traffic_class='human' GROUP BY 1,2 \
         ), {first_touch_sources} \
         SELECT conv.goal_id,ft.source,ft.medium,ft.campaign,ft.channel,ft.landing_page, \
           sum(conv.n)::bigint conversions,count(*)::bigint converters \
         FROM conv JOIN first_touch ft USING(visitor_id) \
         GROUP BY 1,2,3,4,5,6 ORDER BY conversions DESC,converters DESC,2,3,4,5,6"
    );
    type SourceRow = (Uuid, String, String, String, String, String, i64, i64);
    let sources_fut = sqlx::query_as::<_, SourceRow>(&sources_sql)
        .bind(site)
        .bind(start)
        .bind(end)
        .bind(&internal)
        .fetch_all(pool);
    type RecentRow = (
        Uuid,
        DateTime<Utc>,
        String,
        String,
        Option<String>,
        Option<String>,
        Value,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let recent_sql = format!(
        "WITH recent AS ( \
           SELECT gc.goal_id,gc.occurred_at,e.visitor_id,e.path,e.country_code::text country, \
             e.device_type,e.properties \
           FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
           WHERE gc.site_id=$1 AND gc.occurred_at >= $2 AND gc.occurred_at < $3 \
             AND e.traffic_class='human' AND ($4::uuid IS NULL OR gc.goal_id=$4) \
           ORDER BY gc.occurred_at DESC,gc.id LIMIT $5 \
         ), conv AS (SELECT DISTINCT visitor_id FROM recent), {first_touch_recent} \
         SELECT r.goal_id,r.occurred_at,r.visitor_id,r.path,r.country,r.device_type,r.properties, \
           ft.source,ft.medium,ft.campaign,ft.channel,ft.landing_page \
         FROM recent r LEFT JOIN first_touch ft USING(visitor_id) \
         ORDER BY r.occurred_at DESC"
    );
    let recent_fut = sqlx::query_as::<_, RecentRow>(&recent_sql)
        .bind(site)
        .bind(start)
        .bind(end)
        .bind(goal)
        .bind(limit)
        .bind(&internal)
        .fetch_all(pool);
    // O(1) lookup via collection_health PK, falling back to indexed max(occurred_at) when
    // events were inserted directly without updating collection_health.
    let data_through_fut = sqlx::query_scalar::<_, Option<DateTime<Utc>>>(
        "SELECT COALESCE( \
           (SELECT last_accepted_at FROM collection_health WHERE site_id=$1), \
           (SELECT max(occurred_at) FROM events WHERE site_id=$1) \
         )",
    )
    .bind(site)
    .fetch_one(pool);
    let (
        current_visitors,
        previous_visitors,
        current,
        previous,
        daily,
        sources,
        recent,
        data_through,
    ) = tokio::try_join!(
        visitors(start, end),
        visitors(prior, start),
        totals(start, end),
        totals(prior, start),
        daily_fut,
        sources_fut,
        recent_fut,
        data_through_fut
    )?;
    let daily_map: std::collections::HashMap<(Uuid, NaiveDate), (i64, i64)> = daily
        .into_iter()
        .map(|(goal_id, day, convs, uniq)| ((goal_id, day), (convs, uniq)))
        .collect();
    let rate = |converters: i64, visitors: i64| {
        if visitors == 0 {
            0.0
        } else {
            converters as f64 * 100.0 / visitors as f64
        }
    };
    let find = |rows: &[(Uuid, i64, i64)], id: Uuid| {
        rows.iter()
            .find(|row| row.0 == id)
            .map_or((0, 0), |row| (row.1, row.2))
    };
    let names: std::collections::HashMap<Uuid, &str> =
        goals.iter().map(|g| (g.id, g.name.as_str())).collect();
    let goal_rows: Vec<Value> = goals
        .iter()
        .map(|g| {
            let now = find(&current, g.id);
            let before = find(&previous, g.id);
            let days: Vec<Value> = from
                .iter_days()
                .take_while(|day| *day <= to)
                .map(|day| {
                    let (convs, uniq) = daily_map.get(&(g.id, day)).copied().unwrap_or((0, 0));
                    json!({
                        "date":day,
                        "conversions":convs,
                        "uniqueConverters":uniq
                    })
                })
                .collect();
            // Each converter has one first touch, so summing finer rows counts each once.
            let top = |key: &dyn Fn(&SourceRow) -> Value, field: &str| -> Vec<Value> {
                let mut sums: std::collections::HashMap<String, (Value, i64, i64)> =
                    std::collections::HashMap::new();
                for row in sources.iter().filter(|row| row.0 == g.id) {
                    let value = key(row);
                    let total = sums
                        .entry(value.to_string())
                        .or_insert_with(|| (value, 0, 0));
                    total.1 += row.6;
                    total.2 += row.7;
                }
                let mut totals: Vec<(Value, i64, i64)> = sums.into_values().collect();
                totals.sort_by(|a, b| {
                    b.1.cmp(&a.1)
                        .then(b.2.cmp(&a.2))
                        .then_with(|| a.0.to_string().cmp(&b.0.to_string()))
                });
                totals
                    .into_iter()
                    .take(10)
                    .map(|(value, conversions, converters)| {
                        let mut entry = if field.is_empty() {
                            value
                        } else {
                            json!({ field: value })
                        };
                        entry["conversions"] = json!(conversions);
                        entry["uniqueConverters"] = json!(converters);
                        entry
                    })
                    .collect()
            };
            let top_sources = top(
                &|row| json!({"source":row.1,"medium":row.2,"campaign":row.3}),
                "",
            );
            let top_channels = top(&|row| json!(row.4), "channel");
            let top_landing_pages = top(&|row| json!(row.5), "landingPage");
            json!({
                "goalId":g.id,"name":g.name,"eventName":g.event_name,
                "pathPattern":g.path_pattern,"createdAt":g.created_at,
                "conversions":metric(now.0,before.0),
                "uniqueConverters":metric(now.1,before.1),
                "conversionRate":rate(now.1,current_visitors),
                "previousConversionRate":rate(before.1,previous_visitors),
                "daily":days,
                "topSources":top_sources,
                "topChannels":top_channels,
                "topLandingPages":top_landing_pages
            })
        })
        .collect();
    let recent: Vec<Value> = recent
        .into_iter()
        .map(|row| {
            json!({
                "goalId":row.0,"goalName":names.get(&row.0).copied().unwrap_or_default(),
                "occurredAt":row.1,"visitorId":row.2,"page":row.3,"country":row.4,
                "device":row.5,"properties":row.6,
                "source":row.7.unwrap_or_else(|| "(direct)".into()),
                "medium":row.8.unwrap_or_else(|| "(none)".into()),
                "campaign":row.9.unwrap_or_else(|| "(none)".into()),
                "channel":row.10.unwrap_or_else(|| "Direct".into()),
                "landingPage":row.11
            })
        })
        .collect();
    Ok(json!({
      "siteId":site,"from":from,"to":to,"timezone":timezone,
      "generatedAt":Utc::now(),"dataThrough":data_through,
      "visitors":metric(current_visitors,previous_visitors),
      "goals":goal_rows,
      "recentConversions":recent,
      "definitions":{
        "conversion":"One human event that matched the goal's eventName and optional pathPattern.",
        "uniqueConverters":"Distinct site-scoped rotating visitor identifiers with at least one conversion.",
        "conversionRate":"uniqueConverters as a percent of distinct human visitors in the range.",
        "source":"The converter's earliest retained human event, which can precede the range (a visit that started before local midnight): utm_source, else referrer host, else (direct).",
        "channel":"The channel of that first event (Organic Search, AI Assistants, Paid Social, ...), as dimension_report's channel defines it.",
        "landingPage":"The page of that first event: the page the converter first arrived on.",
        "comparison":"Immediately preceding date range with the same number of site-local calendar days."
      },
      "evidence":{
        "source":"Slimlytics goal completions joined to the event store",
        "trafficClass":"human",
        "dateBoundary":"site-local inclusive dates",
        "freshnessField":"dataThrough"
      }
    }))
}

async fn delete_goal(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, goal)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    remove_goal(&s.pool, site, goal).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a goal under the site's goal lock, so it cannot vanish while `ensure_goal` is
/// returning it as reused. True when the goal existed.
async fn remove_goal(pool: &PgPool, site: Uuid, goal: Uuid) -> Result<bool, ApiError> {
    let mut tx = pool.begin().await?;
    lock_site_goals(&mut tx, site, false).await?;
    let deleted = sqlx::query("DELETE FROM goals WHERE id=$1 AND site_id=$2")
        .bind(goal)
        .bind(site)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    Ok(deleted == 1)
}
async fn export_csv(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((a, b, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let pool = s.pool.clone();
    let stream = async_stream::stream! {
        let mut header_writer = csv::Writer::from_writer(Vec::with_capacity(128));
        if header_writer
            .write_record([
                "occurred_at",
                "event_name",
                "path",
                "visitor_id",
                "referrer",
                "campaign",
            ])
            .is_err()
        {
            yield Err(std::io::Error::other("csv header error"));
            return;
        }
        match header_writer.into_inner() {
            Ok(header_bytes) => yield Ok::<Vec<u8>, std::io::Error>(header_bytes),
            Err(_) => {
                yield Err(std::io::Error::other("csv header flush error"));
                return;
            }
        }

        let mut rows = sqlx::query_as::<_, CsvRow>(
            "SELECT occurred_at,event_name,path,visitor_id,referrer_host,utm_campaign \
             FROM events WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3 \
             ORDER BY occurred_at",
        )
        .bind(site)
        .bind(a)
        .bind(b)
        .fetch(&pool);

        let mut buf = Vec::with_capacity(8192);
        let mut buffered_rows = 0_usize;
        while let Some(item) = rows.next().await {
            let row = match item {
                Ok(row) => row,
                Err(err) => {
                    yield Err(std::io::Error::other(err.to_string()));
                    return;
                }
            };
            let serialized = {
                let mut w = csv::WriterBuilder::new()
                    .has_headers(false)
                    .from_writer(&mut buf);
                w.serialize(row).and_then(|_| w.flush().map_err(csv::Error::from))
            };
            if serialized.is_err() {
                yield Err(std::io::Error::other("csv serialize error"));
                return;
            }
            buffered_rows += 1;
            if buffered_rows >= 128 || buf.len() >= 16384 {
                yield Ok(std::mem::take(&mut buf));
                buffered_rows = 0;
            }
        }
        if !buf.is_empty() {
            yield Ok(buf);
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=events.csv",
            ),
        ],
        Body::from_stream(stream),
    ))
}
async fn stream(
    State(s): State<AppState>,
    Path(site): Path<Uuid>,
    headers: HeaderMap,
    Query(q): Query<StreamQuery>,
) -> Result<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let token = q.token.as_deref().ok_or(ApiError::Unauthorized)?;
    // EventSource cannot set Authorization; accept session JWTs or personal API tokens.
    let u = if token.starts_with("slyt_") {
        let row: Option<TokenAccessRow> = sqlx::query_as(
            "SELECT id,user_id,scopes,site_ids,
               (last_used_at IS NULL OR last_used_at < now() - interval '5 minutes')
             FROM api_tokens
             WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>now() AND oauth_resource IS NULL",
        )
        .bind(hash_api_token(token))
        .fetch_optional(&s.pool)
        .await?;
        let (token_id, user_id, scopes, site_ids, touch) = row.ok_or(ApiError::Unauthorized)?;
        if touch {
            let _ = sqlx::query("UPDATE api_tokens SET last_used_at=now() WHERE id=$1")
                .bind(token_id)
                .execute(&s.pool)
                .await;
        }
        let verdict = if !scopes.iter().any(|scope| scope == ANALYTICS_READ) {
            Err(ApiError::Forbidden)
        } else if site_ids.as_ref().is_some_and(|ids| !ids.contains(&site)) {
            Err(ApiError::NotFound)
        } else {
            Ok(())
        };
        write_agent_audit(
            &s.pool,
            AgentAudit {
                user_id,
                api_token_id: Some(token_id),
                site: Some(site),
                action: "GET /api/sites/{id}/stream",
                request_id: request_id(&headers),
                input: &json!({}),
                outcome: if verdict.is_ok() { "allowed" } else { "denied" },
            },
        )
        .await;
        verdict?;
        user_id
    } else {
        authenticate_jwt(&s, token).await?.user_id
    };
    require_site(&s.pool, u, site, false).await?;
    let last = q
        .last_event_id
        .or_else(|| {
            headers
                .get("last-event-id")
                .and_then(|v| v.to_str().ok())?
                .parse()
                .ok()
        })
        .unwrap_or(0);
    let replay: Vec<(i64, Value)> = sqlx::query_as(
        "SELECT id,payload FROM stream_events WHERE site_id=$1 AND id>$2 ORDER BY id LIMIT 1001",
    )
    .bind(site)
    .bind(last)
    .fetch_all(&s.pool)
    .await?;
    let resync = replay.len() > 1000;
    let replay = if resync { Vec::new() } else { replay };
    let rx = s.subscribe_site(site);
    let initial = tokio_stream::iter(replay.into_iter().map(|(id, payload)| {
        Ok(Event::default()
            .id(id.to_string())
            .event("event")
            .json_data(payload)
            .unwrap())
    }));
    let marker = tokio_stream::iter(resync.then(|| {
        Ok(Event::default()
            .event("resync")
            .data("replay window exceeded"))
    }));
    let live = BroadcastStream::new(rx).filter_map(move |item| match item {
        Ok(m) if m.site_id == site => Some(Ok(Event::default()
            .id(m.id.to_string())
            .event("event")
            .json_data(m.payload)
            .unwrap())),
        Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(_)) => {
            Some(Ok(Event::default()
                .event("resync")
                .data("subscriber lagged")))
        }
        _ => None,
    });
    Ok(Sse::new(initial.chain(marker).chain(live)).keep_alive(
        axum::response::sse::KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("heartbeat"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_ip_is_ignored_unless_proxy_is_trusted() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "198.51.100.9, 10.0.0.2".parse().unwrap());
        let peer: IpAddr = "203.0.113.7".parse().unwrap();

        assert_eq!(client_ip(&headers, peer, false), peer);
        assert_eq!(
            client_ip(&headers, peer, true),
            "198.51.100.9".parse::<IpAddr>().unwrap()
        );
    }

    /// First-party proxies forward the visitor's IP with the site's proxy key; anything
    /// unauthenticated keeps today's behaviour so the header can't be used to spoof.
    #[test]
    fn site_proxy_forwards_the_visitor_ip_only_with_its_key() {
        let key: Uuid = "6f1f6c2e-1d5e-4a3b-9f0e-2b7d6c5a4f31".parse().unwrap();
        let peer: IpAddr = "172.18.0.5".parse().unwrap();
        let visitor: IpAddr = "81.2.69.160".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-slimlytics-client-ip", "81.2.69.160".parse().unwrap());
        headers.insert("x-slimlytics-proxy-key", key.to_string().parse().unwrap());
        assert_eq!(collection_ip(&headers, peer, false, key), visitor);
        assert_eq!(collection_ip(&headers, peer, true, key), visitor);

        headers.insert(
            "x-slimlytics-proxy-key",
            Uuid::nil().to_string().parse().unwrap(),
        );
        assert_eq!(
            collection_ip(&headers, peer, false, key),
            peer,
            "wrong key is ignored"
        );

        headers.remove("x-slimlytics-proxy-key");
        assert_eq!(
            collection_ip(&headers, peer, false, key),
            peer,
            "missing key is ignored"
        );

        headers.insert("x-slimlytics-proxy-key", key.to_string().parse().unwrap());
        headers.insert("x-slimlytics-client-ip", "not-an-ip".parse().unwrap());
        assert_eq!(
            collection_ip(&headers, peer, false, key),
            peer,
            "malformed IP is ignored"
        );
    }

    #[test]
    fn malformed_forwarded_ip_falls_back_to_peer() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "not-an-ip".parse().unwrap());
        let peer: IpAddr = "203.0.113.7".parse().unwrap();

        assert_eq!(client_ip(&headers, peer, true), peer);
    }
}
