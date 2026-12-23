//! Revocable read-only share links (#147). Owners and admins publish a fixed selection of
//! aggregate metrics for a fixed trailing date range as a public stats page, a client link or an
//! embedded chart, optionally behind a password and/or an expiry. Anonymous readers resolve the
//! link by token on every request, so revocation, expiry and edits apply at once; computed
//! payloads are cached per link (never per site). Pure rules live in `crate::shares`.
use super::*;
use crate::badges::{badge_value, default_label, render_badge, validate_badge, DEFAULT_PRECISION};
use crate::shares::{
    clean_label, clean_metrics, generate_token, hash_token, issue_unlock, public_payload,
    share_range, token_hint, token_shape_ok, validate_expiry, validate_kind, validate_password,
    validate_range_days, verify_unlock, CACHE_SECONDS, REPORTS, REPORT_ROWS, UNLOCK_TTL_SECONDS,
};
use axum::http::HeaderName;
use serde::Deserializer;

const MAX_ACTIVE_LINKS: i64 = 50;
const ACCESS_HEADER: &str = "x-share-access";

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sites/{site_id}/shares",
            get(list_links).post(create_link),
        )
        .route(
            "/api/sites/{site_id}/shares/{share_id}",
            axum::routing::patch(update_link),
        )
        .route(
            "/api/sites/{site_id}/shares/{share_id}/revoke",
            post(revoke_link),
        )
        .route("/api/shared/{token}", get(view_shared))
        .route("/api/shared/{token}/unlock", post(unlock_shared))
        .route("/api/shared/{token}/badge.svg", get(view_badge))
}

/// `Some(None)` when the field is JSON `null` (clear it), `None` when it is absent (keep it).
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateInput {
    kind: String,
    label: Option<String>,
    metrics: Vec<String>,
    range_days: i32,
    password: Option<String>,
    expires_at: Option<DateTime<Utc>>,
    attribution: Option<bool>,
    /// Badges only: `milestone` (default) or `exact`.
    precision: Option<String>,
    /// Applies one of the caller's portfolio brands (#161). Not for badges.
    portfolio_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateInput {
    label: Option<String>,
    metrics: Option<Vec<String>>,
    range_days: Option<i32>,
    #[serde(default, deserialize_with = "nullable")]
    password: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    expires_at: Option<Option<DateTime<Utc>>>,
    attribution: Option<bool>,
    precision: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    portfolio_id: Option<Option<Uuid>>,
}

#[derive(Deserialize)]
struct UnlockInput {
    password: String,
}

#[derive(sqlx::FromRow)]
struct LinkRow {
    id: Uuid,
    site_id: Uuid,
    kind: String,
    label: String,
    token_hint: String,
    metrics: Vec<String>,
    range_days: i32,
    password_hash: Option<String>,
    expires_at: Option<DateTime<Utc>>,
    attribution: bool,
    revoked_at: Option<DateTime<Utc>>,
    last_viewed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    badge_precision: String,
    portfolio_id: Option<Uuid>,
    /// `None` when unbranded, or while the branding does not apply to this site.
    brand_name: Option<String>,
    #[sqlx(default)]
    excluded_paths: Vec<String>,
}

const LINK_COLUMNS: &str = "id,site_id,kind,label,token_hint,metrics,range_days,password_hash,\
     expires_at,attribution,revoked_at,last_viewed_at,created_at,updated_at,badge_precision,portfolio_id,\
     (SELECT b.display_name FROM portfolio_brands b \
        JOIN portfolio_sites ps ON ps.portfolio_id=b.portfolio_id AND ps.site_id=share_links.site_id \
        JOIN site_memberships bm ON bm.site_id=ps.site_id AND bm.user_id=b.user_id \
          AND bm.role IN ('owner','admin') \
        WHERE b.portfolio_id=share_links.portfolio_id) AS brand_name";

impl LinkRow {
    fn status(&self, now: DateTime<Utc>) -> &'static str {
        if self.revoked_at.is_some() {
            "revoked"
        } else if self.expires_at.is_some_and(|at| at <= now) {
            "expired"
        } else {
            "active"
        }
    }

    /// The owner's view of a link. The token is never stored, so it never appears here.
    fn owner_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "label": self.label,
            "tokenHint": self.token_hint,
            "metrics": self.metrics,
            "rangeDays": self.range_days,
            "hasPassword": self.password_hash.is_some(),
            "expiresAt": self.expires_at,
            "attribution": self.attribution,
            "precision": (self.kind == "badge").then_some(&self.badge_precision),
            "branding": self.portfolio_id.map(|_| json!({
                "name": self.brand_name,
                "active": self.brand_name.is_some(),
            })),
            "status": self.status(Utc::now()),
            "revokedAt": self.revoked_at,
            "lastViewedAt": self.last_viewed_at,
            "createdAt": self.created_at,
        })
    }
}

/// Only owners and admins publish site data; viewers get 403 and non-members 404.
async fn require_manager(pool: &PgPool, user: Uuid, site: Uuid) -> Result<(), ApiError> {
    if role_manages_site(&site_role(pool, user, site).await?) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

// Recheck after slow work and hold the role stable through the mutation's commit.
async fn lock_manager(tx: &mut sqlx::PgConnection, user: Uuid, site: Uuid) -> Result<(), ApiError> {
    let role: String = sqlx::query_scalar(
        "SELECT role::text FROM site_memberships WHERE site_id=$1 AND user_id=$2 FOR SHARE",
    )
    .bind(site)
    .bind(user)
    .fetch_optional(tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    if !role_manages_site(&role) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn may_brand(caller: &Caller, kind: &str) -> Result<(), ApiError> {
    if kind == "badge" {
        return Err(bad("badges cannot carry client branding".into()));
    }
    // Site-limited keys cannot see portfolios, so they cannot publish with one either.
    if caller.site_ids.is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

/// Branding may only be applied by the user who owns it, to a site in that portfolio.
async fn lock_brand_for_site(
    tx: &mut sqlx::PgConnection,
    user: Uuid,
    site: Uuid,
    portfolio: Uuid,
) -> Result<(), ApiError> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT b.portfolio_id FROM portfolio_brands b
         JOIN portfolio_sites ps ON ps.portfolio_id=b.portfolio_id AND ps.site_id=$3
         WHERE b.portfolio_id=$1 AND b.user_id=$2 FOR SHARE OF b,ps",
    )
    .bind(portfolio)
    .bind(user)
    .bind(site)
    .fetch_optional(tx)
    .await?
    .map(|_| ())
    .ok_or(ApiError::NotFound)
}

/// Checks the metrics against the template and holds it stable, so a concurrent template change
/// either sees this link and narrows it, or is seen here.
async fn lock_template(
    tx: &mut sqlx::PgConnection,
    portfolio: Uuid,
    metrics: &[String],
) -> Result<(), ApiError> {
    let key: Option<String> =
        sqlx::query_scalar("SELECT template FROM portfolio_brands WHERE portfolio_id=$1 FOR SHARE")
            .bind(portfolio)
            .fetch_optional(tx)
            .await?;
    let template = key
        .as_deref()
        .and_then(crate::branding::template)
        .ok_or(ApiError::NotFound)?;
    crate::branding::metrics_allowed(template, metrics).map_err(bad)
}

async fn fetch_link(pool: &PgPool, site: Uuid, id: Uuid) -> Result<LinkRow, ApiError> {
    sqlx::query_as(&format!(
        "SELECT {LINK_COLUMNS} FROM share_links WHERE id=$1 AND site_id=$2"
    ))
    .bind(id)
    .bind(site)
    .fetch_optional(pool)
    .await?
    .ok_or(ApiError::NotFound)
}

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

async fn hash_password(password: String) -> Result<String, ApiError> {
    validate_password(&password).map_err(bad)?;
    hash_password_async(password)
        .await
        .map_err(|_| ApiError::Internal)
}

async fn list_links(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_manager(&state.pool, caller.user_id, site).await?;
    let rows: Vec<LinkRow> = sqlx::query_as(&format!(
        "SELECT {LINK_COLUMNS} FROM share_links WHERE site_id=$1 ORDER BY created_at DESC, id"
    ))
    .bind(site)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "shares": rows.iter().map(LinkRow::owner_json).collect::<Vec<_>>(),
        "limit": MAX_ACTIVE_LINKS,
    })))
}

async fn create_link(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
    Json(input): Json<CreateInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_manager(&state.pool, caller.user_id, site).await?;
    let kind = validate_kind(&input.kind).map_err(bad)?;
    let mut label = clean_label(input.label.as_deref(), &kind).map_err(bad)?;
    let metrics = clean_metrics(&input.metrics).map_err(bad)?;
    let range_days = validate_range_days(input.range_days).map_err(bad)?;
    let precision = if kind == "badge" {
        let precision = validate_badge(
            &metrics,
            input.precision.as_deref(),
            input.password.is_some(),
        )
        .map_err(bad)?;
        if input.label.as_deref().is_none_or(|l| l.trim().is_empty()) {
            label = default_label(&metrics[0], range_days);
        }
        precision
    } else if input.precision.is_some() {
        return Err(bad("precision applies only to badges".into()));
    } else {
        DEFAULT_PRECISION.to_owned()
    };
    if input.portfolio_id.is_some() {
        may_brand(&caller, &kind)?;
    }
    let expires_at = validate_expiry(input.expires_at, Utc::now()).map_err(bad)?;
    let password_hash = match input.password {
        Some(password) => Some(hash_password(password).await?),
        None => None,
    };
    let token = generate_token();
    let mut tx = state.pool.begin().await?;
    // Serialize the per-site quota check against concurrent creates.
    sqlx::query("SELECT id FROM sites WHERE id=$1 FOR NO KEY UPDATE")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    lock_manager(&mut tx, caller.user_id, site).await?;
    if let Some(portfolio) = input.portfolio_id {
        lock_brand_for_site(&mut tx, caller.user_id, site, portfolio).await?;
        lock_template(&mut tx, portfolio, &metrics).await?;
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM share_links WHERE site_id=$1 AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(site)
    .fetch_one(&mut *tx)
    .await?;
    if active >= MAX_ACTIVE_LINKS {
        return Err(bad(format!(
            "at most {MAX_ACTIVE_LINKS} active share links per site"
        )));
    }
    let row: LinkRow = sqlx::query_as(&format!(
        "INSERT INTO share_links(site_id,created_by,kind,label,token_hash,token_hint,metrics,
           range_days,password_hash,expires_at,attribution,badge_precision,portfolio_id)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) RETURNING {LINK_COLUMNS}"
    ))
    .bind(site)
    .bind(caller.user_id)
    .bind(&kind)
    .bind(&label)
    .bind(hash_token(&token))
    .bind(token_hint(&token))
    .bind(&metrics)
    .bind(range_days)
    .bind(&password_hash)
    .bind(expires_at)
    .bind(input.attribution.unwrap_or(true))
    .bind(&precision)
    .bind(input.portfolio_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut body = row.owner_json();
    // Shown exactly once; only the hash is kept.
    body["token"] = json!(token);
    Ok((StatusCode::CREATED, Json(body)))
}

async fn update_link(
    State(state): State<AppState>,
    caller: Caller,
    Path((site, id)): Path<(Uuid, Uuid)>,
    Json(input): Json<UpdateInput>,
) -> Result<Json<Value>, ApiError> {
    require_manager(&state.pool, caller.user_id, site).await?;
    let current = fetch_link(&state.pool, site, id).await?;
    if current.status(Utc::now()) != "active" {
        return Err(bad("an inactive link cannot be changed".into()));
    }
    let mut label = match input.label.as_deref() {
        Some(label) => clean_label(Some(label), &current.kind).map_err(bad)?,
        None => current.label.clone(),
    };
    let metrics = match &input.metrics {
        Some(metrics) => clean_metrics(metrics).map_err(bad)?,
        None => current.metrics.clone(),
    };
    let range_days = match input.range_days {
        Some(days) => validate_range_days(days).map_err(bad)?,
        None => current.range_days,
    };
    let expires_at = match input.expires_at {
        Some(at) => validate_expiry(at, Utc::now()).map_err(bad)?,
        None => current.expires_at,
    };
    let precision = if current.kind == "badge" {
        let precision = validate_badge(
            &metrics,
            Some(
                input
                    .precision
                    .as_deref()
                    .unwrap_or(&current.badge_precision),
            ),
            matches!(input.password, Some(Some(_))),
        )
        .map_err(bad)?;
        if input.label.as_deref().map_or_else(
            || current.label == default_label(&current.metrics[0], current.range_days),
            |name| name.trim().is_empty(),
        ) {
            label = default_label(&metrics[0], range_days);
        }
        precision
    } else if input.precision.is_some() {
        return Err(bad("precision applies only to badges".into()));
    } else {
        current.badge_precision.clone()
    };
    let password_hash = match input.password {
        Some(Some(password)) => Some(hash_password(password).await?),
        Some(None) => None,
        None => current.password_hash.clone(),
    };
    if let Some(Some(_)) = input.portfolio_id {
        may_brand(&caller, &current.kind)?;
    }
    let portfolio = input.portfolio_id.unwrap_or(current.portfolio_id);
    let mut tx = state.pool.begin().await?;
    lock_manager(&mut tx, caller.user_id, site).await?;
    // Co-managers cannot repurpose an existing client's token.
    if let Some(previous) = current
        .portfolio_id
        .filter(|_| portfolio != current.portfolio_id)
    {
        may_brand(&caller, &current.kind)?;
        let owned = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM portfolio_brands WHERE portfolio_id=$1 AND user_id=$2)",
        )
        .bind(previous)
        .bind(caller.user_id)
        .fetch_one(&mut *tx)
        .await?;
        if !owned {
            return Err(ApiError::Forbidden);
        }
    }
    if let Some(Some(chosen)) = input.portfolio_id {
        lock_brand_for_site(&mut tx, caller.user_id, site, chosen).await?;
    }
    // Any manager may edit a branded link, but only within its client-safe template.
    if let Some(portfolio) = portfolio {
        lock_template(&mut tx, portfolio, &metrics).await?;
    }
    // updated_at is part of the cache key, so the next view recomputes with the new settings.
    let row: LinkRow = sqlx::query_as(&format!(
        "UPDATE share_links SET label=$3,metrics=$4,range_days=$5,expires_at=$6,password_hash=$7,
           attribution=$8,badge_precision=$10,portfolio_id=$11,updated_at=clock_timestamp()
         WHERE id=$1 AND site_id=$2 AND revoked_at IS NULL AND updated_at=$9
           AND (expires_at IS NULL OR expires_at > clock_timestamp()) RETURNING {LINK_COLUMNS}"
    ))
    .bind(id)
    .bind(site)
    .bind(&label)
    .bind(&metrics)
    .bind(range_days)
    .bind(expires_at)
    .bind(&password_hash)
    .bind(input.attribution.unwrap_or(current.attribution))
    .bind(current.updated_at)
    .bind(&precision)
    .bind(portfolio)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("link changed or expired; reload before editing".into()))?;
    tx.commit().await?;
    forget(&state, id);
    Ok(Json(row.owner_json()))
}

/// Permanent and idempotent: a revoked link never works again; publish a new one instead.
async fn revoke_link(
    State(state): State<AppState>,
    caller: Caller,
    Path((site, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = state.pool.begin().await?;
    lock_manager(&mut tx, caller.user_id, site).await?;
    let row: LinkRow = sqlx::query_as(&format!(
        "UPDATE share_links SET revoked_at=COALESCE(revoked_at,now()),updated_at=clock_timestamp()
         WHERE id=$1 AND site_id=$2 RETURNING {LINK_COLUMNS}"
    ))
    .bind(id)
    .bind(site)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    forget(&state, id);
    Ok(Json(row.owner_json()))
}

type Slot = Arc<tokio::sync::OnceCell<(Instant, Value)>>;
pub(super) type ShareCache =
    std::sync::Mutex<std::collections::HashMap<(Uuid, i64), (Vec<String>, Slot)>>;

// Reserve one cell per link revision before awaiting SQL. Failed or cancelled fills can retry.
fn cache_slot(
    cache: &ShareCache,
    key: (Uuid, i64),
    exclusions: &[String],
) -> Result<Slot, ApiError> {
    let mut entries = cache.lock().map_err(|_| ApiError::Internal)?;
    let fresh = |cell: &Slot| {
        cell.get()
            .is_none_or(|(at, _)| at.elapsed() < Duration::from_secs(CACHE_SECONDS))
    };
    if let Some((rules, cell)) = entries.get(&key) {
        if rules == exclusions && fresh(cell) {
            return Ok(cell.clone());
        }
    }
    entries.remove(&key);
    if entries.len() >= 10_000 {
        entries.retain(|_, (_, cell)| {
            Arc::strong_count(cell) > 1 || (cell.initialized() && fresh(cell))
        });
        if entries.len() >= 10_000 {
            let victim = entries
                .iter()
                .find(|(_, (_, cell))| Arc::strong_count(cell) == 1)
                .map(|(k, _)| *k)
                .ok_or(ApiError::RateLimited)?;
            entries.remove(&victim);
        }
    }
    let cell = Slot::default();
    entries.insert(key, (exclusions.to_vec(), cell.clone()));
    Ok(cell)
}

#[tokio::test]
async fn concurrent_readers_share_one_fill() {
    let cache = ShareCache::default();
    let key = (Uuid::new_v4(), 1);
    let cache_ref = &cache;
    let read = |value: i32| async move {
        let cell = cache_slot(cache_ref, key, &[]).unwrap();
        cell.get_or_init(|| async {
            tokio::task::yield_now().await;
            (Instant::now(), json!(value))
        })
        .await
        .1
        .clone()
    };
    let (a, b) = tokio::join!(read(1), read(2));
    assert_eq!(a, b);
}

fn forget(state: &AppState, id: Uuid) {
    if let Ok(mut entries) = state.share_cache.lock() {
        entries.retain(|(link, _), _| *link != id);
    }
}

/// Resolves a token to a live link. Unknown, malformed, revoked and expired tokens are all a
/// plain 404 so a reader learns nothing about which links exist.
async fn live_link(db: impl sqlx::PgExecutor<'_>, token: &str) -> Result<LinkRow, ApiError> {
    if !token_shape_ok(token) {
        return Err(ApiError::NotFound);
    }
    sqlx::query_as(&format!(
        "SELECT {LINK_COLUMNS}, (SELECT excluded_paths FROM sites WHERE id=share_links.site_id) AS excluded_paths
         FROM share_links WHERE token_hash=$1 AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > now())"
    ))
    .bind(hash_token(token))
    .fetch_optional(db)
    .await?
    .ok_or(ApiError::NotFound)
}

fn shared_response(body: Value) -> Response {
    (
        [
            // Never let a browser or shared cache keep a payload past revocation, or hand a
            // password-protected payload to someone else.
            (header::CACHE_CONTROL, "no-store"),
            // The token is in the page URL; never send it onward.
            (header::REFERRER_POLICY, "no-referrer"),
            (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
        ],
        Json(body),
    )
        .into_response()
}

async fn view_shared(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    // Pin permissions, metrics and branding to one committed snapshot.
    let mut tx = state
        .pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let link = live_link(&mut *tx, &token).await?;
    // A badge token publishes one coarse number as an image, never the JSON dashboard.
    if link.kind == "badge" {
        return Err(ApiError::NotFound);
    }
    let source = client_ip(&headers, peer.ip(), state.trust_proxy);
    if !state.limiter.check(&format!("share:{}:{source}", link.id)) {
        return Err(ApiError::RateLimited);
    }
    // Read on every request, never cached: a site that leaves the portfolio loses the branding
    // on the next view.
    let brand = if link.portfolio_id.is_some() {
        super::branding_routes::brand_for_link(&mut tx, link.id).await?
    } else {
        None
    };
    tx.commit().await?;
    // Fail closed even for inconsistent stored selections, before cache lookup.
    if let Some(b) = &brand {
        let template = crate::branding::template(&b.template).ok_or(ApiError::NotFound)?;
        crate::branding::metrics_allowed(template, &link.metrics)
            .map_err(|_| ApiError::NotFound)?;
    }
    let attribution = link.attribution && brand.as_ref().is_none_or(|b| b.attribution);
    if let Some(hash) = &link.password_hash {
        let unlocked = headers
            .get(ACCESS_HEADER)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|access| {
                verify_unlock(
                    state.jwt_secret.as_bytes(),
                    link.id,
                    hash,
                    access,
                    Utc::now(),
                )
            });
        if !unlocked {
            // Nothing about the site is revealed before the password is entered.
            return Ok(shared_response(
                json!({"locked": true, "kind": link.kind, "attribution": attribution}),
            ));
        }
    }
    let cell = cache_slot(
        &state.share_cache,
        (link.id, link.updated_at.timestamp_micros()),
        &link.excluded_paths,
    )?;
    let mut body = cell
        .get_or_try_init(|| async {
            let body = compute(&state, &link).await?;
            let _ = sqlx::query("UPDATE share_links SET last_viewed_at=now() WHERE id=$1")
                .bind(link.id)
                .execute(&state.pool)
                .await;
            Ok::<_, ApiError>((Instant::now(), body))
        })
        .await?
        .1
        .clone();
    body["attribution"] = json!(attribution);
    body["brand"] = brand.map_or(Value::Null, |b| b.public_json());
    // Reapply current exclusions even to historical rows on warm cache hits.
    if let Some(rows) = body
        .pointer_mut("/data/reports/pages")
        .and_then(Value::as_array_mut)
    {
        rows.retain(|row| {
            row["value"]
                .as_str()
                .is_some_and(|path| !path_excluded(&link.excluded_paths, path))
        });
    }
    Ok(shared_response(body))
}

/// An embeddable milestone badge. The token is resolved against the database on every request,
/// including conditional ones, so revocation and expiry apply on the very next load. Browsers and
/// proxies may store the image but must revalidate it (`no-cache`); unchanged badges answer
/// `304` from the ETag. The total itself is cached per link revision like every share payload.
async fn view_badge(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let link = live_link(&state.pool, &token).await?;
    if link.kind != "badge" {
        return Err(ApiError::NotFound);
    }
    let source = client_ip(&headers, peer.ip(), state.trust_proxy);
    if !state.limiter.check(&format!("share:{}:{source}", link.id)) {
        return Err(ApiError::RateLimited);
    }
    let cell = cache_slot(
        &state.share_cache,
        (link.id, link.updated_at.timestamp_micros()),
        &link.excluded_paths,
    )?;
    let total = cell
        .get_or_try_init(|| async {
            let total = badge_total(&state, &link).await?;
            let _ = sqlx::query("UPDATE share_links SET last_viewed_at=now() WHERE id=$1")
                .bind(link.id)
                .execute(&state.pool)
                .await;
            Ok::<_, ApiError>((Instant::now(), json!(total)))
        })
        .await?
        .1
        .as_i64()
        .unwrap_or(0);
    let metric = link
        .metrics
        .first()
        .map(String::as_str)
        .unwrap_or("visitors");
    let badge = render_badge(
        &link.label,
        &badge_value(total, &link.badge_precision),
        metric,
        link.attribution,
    );
    let common = [
        (header::CACHE_CONTROL, "no-cache, max-age=0"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        ),
        (
            HeaderName::from_static("cross-origin-resource-policy"),
            "cross-origin",
        ),
        (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
    ];
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|tags| tags.split(',').any(|tag| tag.trim() == badge.etag));
    if matches {
        return Ok((
            StatusCode::NOT_MODIFIED,
            common,
            [(header::ETAG, badge.etag)],
        )
            .into_response());
    }
    Ok((
        common,
        [
            (
                header::CONTENT_TYPE,
                "image/svg+xml; charset=utf-8".to_owned(),
            ),
            (header::ETAG, badge.etag),
        ],
        badge.svg,
    )
        .into_response())
}

/// The badge's one total over the link's range, from the private overview query.
async fn badge_total(state: &AppState, link: &LinkRow) -> Result<i64, ApiError> {
    let timezone: String = sqlx::query_scalar("SELECT timezone FROM sites WHERE id=$1")
        .bind(link.site_id)
        .fetch_one(&state.pool)
        .await?;
    let zone: chrono_tz::Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let (from, to) = share_range(
        link.range_days,
        Utc::now().with_timezone(&zone).date_naive(),
    );
    let ((start, end, _), _) = bounds(&state.pool, link.site_id, from, to).await?;
    let (views, visitors, sessions, _) = counts(
        &state.pool,
        link.site_id,
        start,
        end,
        TrafficView::Human,
        &exclusion_patterns(&link.excluded_paths),
    )
    .await?;
    match link.metrics.first().map(String::as_str) {
        Some("pageViews") => Ok(views),
        Some("sessions") => Ok(sessions),
        Some("visitors") => Ok(visitors),
        _ => Err(ApiError::Internal),
    }
}

/// The link's payload: its own metrics over its own range, through the same queries as the
/// private dashboard, then reduced to the allowlist in `crate::shares::public_payload`.
async fn compute(state: &AppState, link: &LinkRow) -> Result<Value, ApiError> {
    let (name, timezone): (String, String) =
        sqlx::query_as("SELECT name,timezone FROM sites WHERE id=$1")
            .bind(link.site_id)
            .fetch_one(&state.pool)
            .await?;
    let zone: chrono_tz::Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let (from, to) = share_range(
        link.range_days,
        Utc::now().with_timezone(&zone).date_naive(),
    );
    let patterns = exclusion_patterns(&link.excluded_paths);
    let overview = overview_data(
        state,
        link.site_id,
        &RangeQuery {
            from,
            to,
            compare: Default::default(),
            traffic: Default::default(),
        },
        &patterns,
    )
    .await?;
    let overview = serde_json::to_value(overview).map_err(|_| ApiError::Internal)?;
    let mut reports = serde_json::Map::new();
    for name in REPORTS
        .iter()
        .filter(|name| link.metrics.iter().any(|m| m == *name))
    {
        let rows = report_rows(
            state,
            link.site_id,
            name,
            &ReportQuery {
                focus: None,
                from,
                to,
                limit: Some(REPORT_ROWS),
                traffic: Default::default(),
            },
            &patterns,
        )
        .await?;
        reports.insert(
            (*name).to_owned(),
            serde_json::to_value(rows).map_err(|_| ApiError::Internal)?,
        );
    }
    Ok(json!({
        "locked": false,
        "kind": link.kind,
        "label": link.label,
        "siteName": name,
        "metrics": link.metrics,
        "range": {"from": from, "to": to, "days": link.range_days},
        "data": public_payload(&link.metrics, &overview, &reports),
    }))
}

async fn unlock_shared(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(input): Json<UnlockInput>,
) -> Result<Response, ApiError> {
    let link = live_link(&state.pool, &token).await?;
    let Some(hash) = link.password_hash.clone() else {
        return Err(bad("this link has no password".into()));
    };
    // One reader exhausting their budget must not lock out the entire client link.
    let source = client_ip(&headers, peer.ip(), state.trust_proxy);
    if input.password.len() > 1024
        || !state
            .login_limiter
            .check(&format!("share:{}:{source}", link.id))
        || !state.limiter.check(&format!("unlock:{}", link.id))
    {
        return Err(ApiError::RateLimited);
    }
    if !verify_password_async(input.password, hash.clone())
        .await
        .unwrap_or(false)
    {
        return Err(ApiError::Unauthorized);
    }
    let now = Utc::now();
    let access = issue_unlock(state.jwt_secret.as_bytes(), link.id, &hash, now);
    Ok(shared_response(json!({
        "accessToken": access,
        "expiresAt": now + ChronoDuration::seconds(UNLOCK_TTL_SECONDS),
    })))
}
