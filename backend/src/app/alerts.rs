//! Per-user alert rules for a site and the caller's notification inbox (#144).
//! Rules are opt-in and private to the user who made them. Viewers may use in-app alerts;
//! webhooks need an owner or admin, since they send site figures off Slimlytics.
use super::*;
use crate::alerts::{rule_signing_secret, Kind};

const MAX_THRESHOLD: f64 = 1e12;
const MAX_COOLDOWN_MINUTES: i32 = 10_080;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/sites/{site_id}/alerts", get(list_rules))
        .route(
            "/api/sites/{site_id}/alerts/{kind}",
            axum::routing::put(put_rule),
        )
        .route("/api/account/notifications", get(list_notifications))
        .route(
            "/api/account/notifications/{notification_id}/retry",
            post(retry_notification),
        )
        .route(
            "/api/account/notifications/{notification_id}/read",
            post(read_notification),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RuleInput {
    enabled: Option<bool>,
    threshold: Option<f64>,
    cooldown_minutes: Option<i32>,
    channel: Option<String>,
    webhook_url: Option<String>,
}

type RuleRow = (
    Uuid,
    String,
    bool,
    f64,
    i32,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<f64>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

const RULE_SELECT: &str = "SELECT r.id,r.kind,r.enabled,r.threshold,r.cooldown_minutes,r.channel,
       r.webhook_url,s.status,s.availability,s.last_value,s.last_triggered_at,
       s.last_recovered_at,s.last_evaluated_at
     FROM alert_rules r LEFT JOIN alert_states s ON s.rule_id=r.id";

fn rule_json(kind: Kind, row: Option<&RuleRow>) -> Value {
    let mut body = json!({
        "kind": kind.as_str(),
        "label": kind.label(),
        "unit": kind.unit(),
        "enabled": false,
        "threshold": kind.default_threshold(),
        "cooldownMinutes": kind.default_cooldown_minutes(),
        "channel": "inApp",
        "webhookUrl": null,
        "state": null,
    });
    if let Some(r) = row {
        body["id"] = json!(r.0);
        body["enabled"] = json!(r.2);
        body["threshold"] = json!(r.3);
        body["cooldownMinutes"] = json!(r.4);
        body["channel"] = json!(r.5);
        body["webhookUrl"] = json!(r.6);
        if r.7.is_some() {
            body["state"] = json!({
                "status": r.7, "availability": r.8, "lastValue": r.9,
                "lastTriggeredAt": r.10, "lastRecoveredAt": r.11, "lastEvaluatedAt": r.12,
            });
        }
    }
    body
}

async fn list_rules(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let role = site_role(&state.pool, caller.user_id, site).await?;
    let rows: Vec<RuleRow> = sqlx::query_as(&format!(
        "{RULE_SELECT} WHERE r.user_id=$1 AND r.site_id=$2"
    ))
    .bind(caller.user_id)
    .bind(site)
    .fetch_all(&state.pool)
    .await?;
    let rules: Vec<Value> = Kind::ALL
        .into_iter()
        .map(|kind| {
            let mut rule = rule_json(kind, rows.iter().find(|r| r.1 == kind.as_str()));
            if caller.token_scopes.is_some() || role == "viewer" {
                rule["webhookUrl"] = Value::Null;
            }
            rule
        })
        .collect();
    Ok(Json(json!({
        "siteId": site,
        "canUseWebhook": role != "viewer" && caller.token_scopes.is_none(),
        "rules": rules,
    })))
}

async fn put_rule(
    State(state): State<AppState>,
    caller: Caller,
    Path((site, kind)): Path<(Uuid, String)>,
    Json(input): Json<RuleInput>,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    let mut tx = state.pool.begin().await?;
    // The membership exists even on first PUT. Lock before reading defaults, and
    // keep the permission decision stable until the rule change commits.
    let role: String = sqlx::query_scalar(
        "SELECT role::text FROM site_memberships WHERE site_id=$1 AND user_id=$2 FOR UPDATE",
    )
    .bind(site)
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let kind = Kind::parse(&kind).ok_or(ApiError::NotFound)?;
    let existing: Option<RuleRow> = sqlx::query_as(&format!(
        "{RULE_SELECT} WHERE r.user_id=$1 AND r.site_id=$2 AND r.kind=$3 FOR UPDATE OF r"
    ))
    .bind(user)
    .bind(site)
    .bind(kind.as_str())
    .fetch_optional(&mut *tx)
    .await?;
    let enabled = input
        .enabled
        .or(existing.as_ref().map(|r| r.2))
        .unwrap_or(false);
    let threshold = input
        .threshold
        .or(existing.as_ref().map(|r| r.3))
        .unwrap_or(kind.default_threshold());
    let cooldown = input
        .cooldown_minutes
        .or(existing.as_ref().map(|r| r.4))
        .unwrap_or(kind.default_cooldown_minutes());
    let channel = input
        .channel
        .or(existing.as_ref().map(|r| r.5.clone()))
        .unwrap_or_else(|| "inApp".into());
    let webhook_url = input
        .webhook_url
        .or(existing.as_ref().and_then(|r| r.6.clone()));
    if !matches!(channel.as_str(), "inApp" | "webhook") {
        return Err(ApiError::BadRequest(
            "channel must be inApp or webhook".into(),
        ));
    }
    if channel == "webhook" && (role == "viewer" || caller.token_scopes.is_some()) {
        return Err(ApiError::Forbidden);
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold > MAX_THRESHOLD {
        return Err(ApiError::BadRequest(
            "threshold must be a positive number".into(),
        ));
    }
    if !(0..=MAX_COOLDOWN_MINUTES).contains(&cooldown) {
        return Err(ApiError::BadRequest(format!(
            "cooldownMinutes must be 0-{MAX_COOLDOWN_MINUTES}"
        )));
    }
    let webhook_url = if channel == "webhook" {
        let url = webhook_url
            .ok_or_else(|| ApiError::BadRequest("webhookUrl is required for webhooks".into()))?;
        if url.len() > 2048 {
            return Err(ApiError::BadRequest("webhookUrl is too long".into()));
        }
        validate_webhook_url(&url).map_err(|message| ApiError::BadRequest(message.into()))?;
        Some(url)
    } else {
        None
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO alert_rules(user_id,site_id,kind,enabled,threshold,cooldown_minutes,channel,webhook_url)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8)
         ON CONFLICT (user_id,site_id,kind) DO UPDATE SET enabled=EXCLUDED.enabled,
           threshold=EXCLUDED.threshold,cooldown_minutes=EXCLUDED.cooldown_minutes,
           channel=EXCLUDED.channel,webhook_url=EXCLUDED.webhook_url,updated_at=now()
         RETURNING id",
    )
    .bind(user)
    .bind(site)
    .bind(kind.as_str())
    .bind(enabled)
    .bind(threshold)
    .bind(cooldown)
    .bind(&channel)
    .bind(&webhook_url)
    .fetch_one(&mut *tx)
    .await?;
    if !enabled
        || existing
            .as_ref()
            .is_some_and(|r| !r.2 || r.5 != channel || r.6 != webhook_url)
    {
        if enabled {
            // Preserve the dedupe key and invalidate any old worker's lease.
            sqlx::query(
                "UPDATE alert_notifications SET status='pending',channel=$2,attempts=0,
                locked_until=NULL,last_error=NULL,next_attempt_at=now()
                WHERE rule_id=$1 AND delivered_at IS NULL AND
                (status IN ('pending','delivering','failed') OR ($3 AND status='cancelled'))",
            )
            .bind(id)
            .bind(&channel)
            .bind(kind.one_shot())
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query("UPDATE alert_notifications SET status='cancelled',locked_until=NULL,last_error='Rule disabled' WHERE rule_id=$1 AND status IN ('pending','delivering','failed')")
            .bind(id).execute(&mut *tx).await?;
            if !kind.one_shot() {
                // Re-evaluate live conditions on opt-in, keeping the episode counter unique.
                sqlx::query("UPDATE alert_states SET status='ok',subject=NULL,last_triggered_at=NULL WHERE rule_id=$1")
                    .bind(id).execute(&mut *tx).await?;
            }
        }
    }
    let row: RuleRow = sqlx::query_as(&format!("{RULE_SELECT} WHERE r.id=$1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    let mut body = rule_json(kind, Some(&row));
    if channel == "webhook" {
        body["signingSecret"] = json!(rule_signing_secret(&state.identity_secret, id));
    }
    Ok(Json(body))
}

type NotificationRow = (
    Uuid,
    Uuid,
    String,
    String,
    String,
    String,
    Value,
    String,
    i32,
    Option<String>,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

/// Only notifications for sites the caller can still see.
const NOTIFICATION_SELECT: &str = "SELECT n.id,n.site_id,st.name,n.kind,n.transition,n.channel,
       n.payload,n.status,n.attempts,n.last_error,n.next_attempt_at,n.created_at,n.delivered_at,
       n.read_at
     FROM alert_notifications n
     JOIN site_memberships m ON m.site_id=n.site_id AND m.user_id=n.user_id
     JOIN sites st ON st.id=n.site_id";

fn notification_json(n: &NotificationRow) -> Value {
    json!({
        "id": n.0, "siteId": n.1, "siteName": n.2, "kind": n.3, "transition": n.4,
        "channel": n.5, "title": n.6["title"], "payload": n.6, "status": n.7,
        "attempts": n.8, "lastError": n.9, "nextAttemptAt": n.10, "createdAt": n.11,
        "deliveredAt": n.12, "readAt": n.13,
    })
}

#[derive(Deserialize)]
struct NotificationQuery {
    limit: Option<i64>,
}

async fn list_notifications(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<NotificationQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let rows: Vec<NotificationRow> = sqlx::query_as(&format!(
        "{NOTIFICATION_SELECT} WHERE n.user_id=$1 ORDER BY n.created_at DESC,n.id LIMIT $2"
    ))
    .bind(caller.user_id)
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alert_notifications n
         JOIN site_memberships m ON m.site_id=n.site_id AND m.user_id=n.user_id
         WHERE n.user_id=$1 AND n.read_at IS NULL",
    )
    .bind(caller.user_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({
        "notifications": rows.iter().map(notification_json).collect::<Vec<_>>(),
        "unread": unread,
    })))
}

async fn owned_notification(
    pool: &PgPool,
    user: Uuid,
    id: Uuid,
) -> Result<NotificationRow, ApiError> {
    sqlx::query_as(&format!(
        "{NOTIFICATION_SELECT} WHERE n.user_id=$1 AND n.id=$2"
    ))
    .bind(user)
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or(ApiError::NotFound)
}

/// Requeues a notification that ran out of delivery attempts.
async fn retry_notification(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let existing = owned_notification(&state.pool, caller.user_id, id).await?;
    if existing.7 != "failed" {
        return Err(ApiError::BadRequest(
            "only failed notifications can be retried".into(),
        ));
    }
    sqlx::query(
        "UPDATE alert_notifications SET status='pending',attempts=0,next_attempt_at=now(),
           locked_until=NULL WHERE id=$1 AND user_id=$2 AND status='failed'",
    )
    .bind(id)
    .bind(caller.user_id)
    .execute(&state.pool)
    .await?;
    let row = owned_notification(&state.pool, caller.user_id, id).await?;
    Ok(Json(notification_json(&row)))
}

async fn read_notification(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    owned_notification(&state.pool, caller.user_id, id).await?;
    sqlx::query(
        "UPDATE alert_notifications SET read_at=COALESCE(read_at,now()) WHERE id=$1 AND user_id=$2",
    )
    .bind(id)
    .bind(caller.user_id)
    .execute(&state.pool)
    .await?;
    let row = owned_notification(&state.pool, caller.user_id, id).await?;
    Ok(Json(notification_json(&row)))
}
