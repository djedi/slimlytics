//! The caller's alert destinations (#146): Slack, Discord, Telegram and signed webhooks.
//! Destinations are personal and session-only (API tokens cannot read or change them, since they
//! hold credentials). Site filters may only name sites the caller owns or administers, and
//! notifications are only forwarded for such sites. Credentials are write-only.
use super::*;
use crate::alerts::Kind;
use crate::destinations::{self as d, DestinationKind, MAX_DESTINATIONS_PER_USER};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/account/alert-destinations",
            get(list_destinations).post(create_destination),
        )
        .route(
            "/api/account/alert-destinations/{destination_id}",
            axum::routing::patch(update_destination).delete(delete_destination),
        )
        .route(
            "/api/account/alert-destinations/{destination_id}/test",
            post(test_destination),
        )
        .route(
            "/api/account/alert-destinations/{destination_id}/rotate-secret",
            post(rotate_secret),
        )
        .route(
            "/api/account/alert-destinations/{destination_id}/revoke",
            post(revoke_destination),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DestinationInput {
    kind: Option<String>,
    name: Option<String>,
    enabled: Option<bool>,
    url: Option<String>,
    bot_token: Option<String>,
    chat_id: Option<String>,
    site_ids: Option<Vec<Uuid>>,
    kinds: Option<Vec<String>>,
    transitions: Option<Vec<String>>,
}

type DestinationRow = (
    Uuid,
    String,
    String,
    String,
    String,
    Vec<Uuid>,
    Vec<String>,
    Vec<String>,
    i32,
    Option<DateTime<Utc>>,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

const DESTINATION_SELECT: &str = "SELECT id,kind,name,target_hint,status,site_ids,kinds,
       transitions,consecutive_failures,last_delivered_at,last_error,created_at,revoked_at
     FROM alert_destinations";

type DeliveryRow = (
    Uuid,
    Uuid,
    bool,
    String,
    i32,
    Option<String>,
    Value,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

fn destination_json(row: &DestinationRow, deliveries: &[DeliveryRow]) -> Value {
    json!({
        "id": row.0, "kind": row.1, "name": row.2, "target": row.3, "status": row.4,
        "siteIds": row.5, "kinds": row.6, "transitions": row.7,
        "consecutiveFailures": row.8, "lastDeliveredAt": row.9, "lastError": row.10,
        "createdAt": row.11, "revokedAt": row.12,
        "recentDeliveries": deliveries.iter().filter(|x| x.1 == row.0).map(|x| json!({
            "id": x.0, "isTest": x.2, "status": x.3, "attempts": x.4, "lastError": x.5,
            "title": x.6["title"], "nextAttemptAt": x.7, "createdAt": x.8, "deliveredAt": x.9,
        })).collect::<Vec<_>>(),
    })
}

/// Destinations hold credentials, so only dashboard sessions manage them.
fn require_session(caller: &Caller) -> Result<(), ApiError> {
    if caller.token_scopes.is_some() {
        Err(ApiError::Forbidden)
    } else {
        Ok(())
    }
}

/// A request that conflicts with the destination's state. The API reports these as 400.
fn conflict(message: &str) -> Response {
    ApiError::BadRequest(message.to_owned()).into_response()
}

async fn load(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Value, ApiError> {
    let row: DestinationRow =
        sqlx::query_as(&format!("{DESTINATION_SELECT} WHERE id=$1 AND user_id=$2"))
            .bind(id)
            .bind(user)
            .fetch_optional(pool)
            .await?
            .ok_or(ApiError::NotFound)?;
    let deliveries = recent_deliveries(pool, user, Some(id)).await?;
    Ok(destination_json(&row, &deliveries))
}

async fn recent_deliveries(
    pool: &PgPool,
    user: Uuid,
    only: Option<Uuid>,
) -> Result<Vec<DeliveryRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id,destination_id,is_test,status,attempts,last_error,payload,next_attempt_at,
                created_at,delivered_at
         FROM (SELECT x.*,row_number() OVER (PARTITION BY destination_id
                 ORDER BY enqueue_order DESC) AS rank
               FROM alert_destination_deliveries x
               WHERE x.user_id=$1 AND ($2::uuid IS NULL OR x.destination_id=$2)) ranked
         WHERE rank<=5 ORDER BY enqueue_order DESC",
    )
    .bind(user)
    .bind(only)
    .fetch_all(pool)
    .await?)
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(ApiError::BadRequest("name must be 1-80 characters".into()));
    }
    Ok(name.to_owned())
}

fn clean_kinds(kinds: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for kind in kinds {
        let kind = Kind::parse(&kind)
            .ok_or_else(|| ApiError::BadRequest(format!("unknown alert kind: {kind}")))?;
        if !out.iter().any(|k| k == kind.as_str()) {
            out.push(kind.as_str().to_owned());
        }
    }
    Ok(out)
}

fn clean_transitions(transitions: Vec<String>) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::new();
    for t in transitions {
        if !matches!(t.as_str(), "triggered" | "recovered") {
            return Err(ApiError::BadRequest(
                "transitions may contain triggered and recovered".into(),
            ));
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    if out.is_empty() {
        return Err(ApiError::BadRequest(
            "choose at least one transition".into(),
        ));
    }
    Ok(out)
}

/// Every site in a filter must be one the caller owns or administers.
async fn clean_sites(pool: &PgPool, user: Uuid, sites: Vec<Uuid>) -> Result<Vec<Uuid>, ApiError> {
    let mut sites = sites;
    sites.sort();
    sites.dedup();
    if sites.len() > 200 {
        return Err(ApiError::BadRequest("too many sites".into()));
    }
    let allowed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM site_memberships WHERE user_id=$1 AND site_id=ANY($2)
           AND role IN ('owner','admin')",
    )
    .bind(user)
    .bind(&sites)
    .fetch_one(pool)
    .await?;
    if allowed != sites.len() as i64 {
        return Err(ApiError::Forbidden);
    }
    Ok(sites)
}

async fn list_destinations(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Value>, ApiError> {
    require_session(&caller)?;
    let rows: Vec<DestinationRow> = sqlx::query_as(&format!(
        "{DESTINATION_SELECT} WHERE user_id=$1 ORDER BY created_at,id"
    ))
    .bind(caller.user_id)
    .fetch_all(&state.pool)
    .await?;
    let deliveries = recent_deliveries(&state.pool, caller.user_id, None).await?;
    Ok(Json(json!({
        "destinations": rows.iter().map(|r| destination_json(r, &deliveries)).collect::<Vec<_>>(),
        "limit": MAX_DESTINATIONS_PER_USER,
    })))
}

async fn create_destination(
    State(state): State<AppState>,
    caller: Caller,
    Json(input): Json<DestinationInput>,
) -> Result<Response, ApiError> {
    require_session(&caller)?;
    let user = caller.user_id;
    let kind = input
        .kind
        .as_deref()
        .and_then(DestinationKind::parse)
        .ok_or_else(|| {
            ApiError::BadRequest("kind must be slack, discord, telegram or webhook".into())
        })?;
    if input.enabled == Some(false) {
        return Err(ApiError::BadRequest(
            "new destinations start enabled".into(),
        ));
    }
    let name = clean_name(input.name.as_deref().unwrap_or_default())?;
    let (credential, hint) = d::validate(
        kind,
        input.url.as_deref(),
        input.bot_token.as_deref(),
        input.chat_id.as_deref(),
    )
    .map_err(ApiError::BadRequest)?;
    let kinds = clean_kinds(input.kinds.unwrap_or_default())?;
    let transitions = clean_transitions(
        input
            .transitions
            .unwrap_or_else(|| vec!["triggered".into(), "recovered".into()]),
    )?;
    let sites = clean_sites(&state.pool, user, input.site_ids.unwrap_or_default()).await?;
    let sealed = d::seal(&state.identity_secret, &credential).map_err(|_| ApiError::Internal)?;
    let mut tx = state.pool.begin().await?;
    // Serialize creations per user so the limit holds.
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_destinations WHERE user_id=$1 AND status<>'revoked'",
    )
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_DESTINATIONS_PER_USER {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_DESTINATIONS_PER_USER} destinations"
        )));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO alert_destinations(user_id,kind,name,target_hint,secret_ciphertext,site_ids,
           kinds,transitions) VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
    )
    .bind(user)
    .bind(kind.as_str())
    .bind(&name)
    .bind(&hint)
    .bind(&sealed)
    .bind(&sites)
    .bind(&kinds)
    .bind(&transitions)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut body = load(&state.pool, user, id).await?;
    if kind == DestinationKind::Webhook {
        // Shown once; derived, so it can be rotated but never read back.
        body["signingSecret"] = json!(d::signing_secret(&state.identity_secret, id, 1));
    }
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

type Current = (String, String);

async fn current(pool: &PgPool, user: Uuid, id: Uuid) -> Result<Current, ApiError> {
    sqlx::query_as("SELECT kind,status FROM alert_destinations WHERE id=$1 AND user_id=$2")
        .bind(id)
        .bind(user)
        .fetch_optional(pool)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn update_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
    Json(input): Json<DestinationInput>,
) -> Result<Response, ApiError> {
    let user = caller.user_id;
    require_session(&caller)?;
    let (kind, status) = current(&state.pool, user, id).await?;
    if status == "revoked" {
        return Ok(conflict(
            "a revoked destination cannot be changed; create a new one",
        ));
    }
    if input.kind.as_deref().is_some_and(|k| k != kind) {
        return Err(ApiError::BadRequest("kind cannot be changed".into()));
    }
    let kind = DestinationKind::parse(&kind).ok_or(ApiError::Internal)?;
    let name = input.name.as_deref().map(clean_name).transpose()?;
    let sealed = if input.url.is_some() || input.bot_token.is_some() || input.chat_id.is_some() {
        let (credential, hint) = d::validate(
            kind,
            input.url.as_deref(),
            input.bot_token.as_deref(),
            input.chat_id.as_deref(),
        )
        .map_err(ApiError::BadRequest)?;
        Some((
            d::seal(&state.identity_secret, &credential).map_err(|_| ApiError::Internal)?,
            hint,
        ))
    } else {
        None
    };
    let kinds = input.kinds.map(clean_kinds).transpose()?;
    let transitions = input.transitions.map(clean_transitions).transpose()?;
    let sites = match input.site_ids {
        Some(sites) => Some(clean_sites(&state.pool, user, sites).await?),
        None => None,
    };
    let mut tx = state.pool.begin().await?;
    // PostgreSQL now() is stable for the transaction, including RETURNING.
    let new_window: Option<bool> = sqlx::query_scalar(
        "UPDATE alert_destinations SET
           name=COALESCE($3,name),
           secret_ciphertext=COALESCE($4,secret_ciphertext),
           target_hint=COALESCE($5,target_hint),
           kinds=COALESCE($6,kinds),
           transitions=COALESCE($7,transitions),
           site_ids=COALESCE($8,site_ids),
           status=CASE WHEN $9::boolean IS NULL THEN status WHEN $9 THEN 'active' ELSE 'disabled' END,
           active_since=CASE WHEN ($9 AND status<>'active') OR $4 IS NOT NULL
             OR ($6 IS NOT NULL AND $6<>kinds) OR ($7 IS NOT NULL AND $7<>transitions)
             OR ($8 IS NOT NULL AND $8<>site_ids) THEN now() ELSE active_since END,
           consecutive_failures=CASE WHEN $9 AND status<>'active' THEN 0 ELSE consecutive_failures END,
           last_error=CASE WHEN $9 AND status<>'active' THEN NULL ELSE last_error END,
           updated_at=now()
         WHERE id=$1 AND user_id=$2 AND status<>'revoked'
         RETURNING active_since=now()",
    )
    .bind(id)
    .bind(user)
    .bind(name)
    .bind(sealed.as_ref().map(|s| &s.0))
    .bind(sealed.as_ref().map(|s| &s.1))
    .bind(kinds)
    .bind(transitions)
    .bind(sites)
    .bind(input.enabled)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(new_window) = new_window else {
        return Ok(conflict(
            "a revoked destination cannot be changed; create a new one",
        ));
    };
    if input.enabled == Some(false) {
        cancel_outstanding(&mut tx, id, "Destination disabled").await?;
    } else if new_window {
        cancel_outstanding(&mut tx, id, "Destination changed").await?;
    }
    tx.commit().await?;
    Ok(Json(load(&state.pool, user, id).await?).into_response())
}

async fn cancel_outstanding(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    reason: &str,
) -> Result<(), ApiError> {
    // A request already sent by a worker cannot be recalled; its lease is invalidated.
    sqlx::query(
        "UPDATE alert_destination_deliveries SET status='cancelled',locked_until=NULL,last_error=$2
         WHERE destination_id=$1 AND status IN ('pending','delivering')",
    )
    .bind(id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn test_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let user = caller.user_id;
    require_session(&caller)?;
    let (_, status) = current(&state.pool, user, id).await?;
    if status != "active" {
        return Ok(conflict("enable the destination before sending a test"));
    }
    let payload = json!({
        "type": "slimlytics.test",
        "schemaVersion": "2026-12-21",
        "title": "Test delivery from Slimlytics. Alerts will arrive here.",
        "occurredAt": Utc::now(),
    });
    let queued: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO alert_destination_deliveries(destination_id,user_id,is_test,payload)
         SELECT id,user_id,true,$3 FROM alert_destinations
         WHERE id=$1 AND user_id=$2 AND status='active'
         ON CONFLICT (destination_id) WHERE is_test AND status IN ('pending','delivering')
         DO NOTHING RETURNING id",
    )
    .bind(id)
    .bind(user)
    .bind(payload)
    .fetch_optional(&state.pool)
    .await?;
    let Some(delivery) = queued else {
        return Err(ApiError::RateLimited);
    };
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"deliveryId": delivery, "status": "pending"})),
    )
        .into_response())
}

async fn rotate_secret(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let user = caller.user_id;
    require_session(&caller)?;
    let (kind, status) = current(&state.pool, user, id).await?;
    if status == "revoked" {
        return Ok(conflict("a revoked destination cannot be changed"));
    }
    if kind != "webhook" {
        return Err(ApiError::BadRequest(
            "only webhook destinations have a signing secret".into(),
        ));
    }
    let version: Option<i32> = sqlx::query_scalar(
        "UPDATE alert_destinations SET signing_version=signing_version+1,updated_at=now()
         WHERE id=$1 AND user_id=$2 AND status<>'revoked' RETURNING signing_version",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(&state.pool)
    .await?;
    let Some(version) = version else {
        return Ok(conflict("a revoked destination cannot be changed"));
    };
    let mut body = load(&state.pool, user, id).await?;
    body["signingSecret"] = json!(d::signing_secret(&state.identity_secret, id, version));
    Ok(Json(body).into_response())
}

/// Permanently stops a destination and erases its credential. Cannot be undone.
async fn revoke_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    require_session(&caller)?;
    current(&state.pool, user, id).await?;
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE alert_destinations SET status='revoked',secret_ciphertext=NULL,
           revoked_at=COALESCE(revoked_at,now()),updated_at=now()
         WHERE id=$1 AND user_id=$2",
    )
    .bind(id)
    .bind(user)
    .execute(&mut *tx)
    .await?;
    cancel_outstanding(&mut tx, id, "Destination revoked").await?;
    tx.commit().await?;
    Ok(Json(load(&state.pool, user, id).await?))
}

async fn delete_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let user = caller.user_id;
    require_session(&caller)?;
    current(&state.pool, user, id).await?;
    sqlx::query("DELETE FROM alert_destinations WHERE id=$1 AND user_id=$2")
        .bind(id)
        .bind(user)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
