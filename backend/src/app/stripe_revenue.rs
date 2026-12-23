//! Opt-in Stripe adapter routes: per-site setup status, connect and disconnect, and the signed
//! webhook receiver that feeds `revenue_attribution_routes::record`. Slimlytics never stores a
//! Stripe API key and never calls Stripe. Mapping lives in `crate::stripe_revenue`.
use super::revenue_attribution_routes::{record, Outcome, Source};
use super::*;
use crate::billing::verify_webhook_signature;
use crate::revenue::ConversionInput;
use crate::stripe_revenue::{map_event, valid_signing_secret, Mapped, SIGNATURE_TOLERANCE_SECONDS};
use axum::body::Bytes;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sites/{site_id}/integrations/stripe",
            get(status).put(connect).delete(disconnect),
        )
        .route(
            "/api/integrations/stripe/{connection}/webhook",
            post(webhook),
        )
}

fn sealing_key(identity_secret: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(identity_secret).expect("HMAC accepts any key");
    mac.update(b"slimlytics-stripe-revenue-signing-secret");
    mac.finalize().into_bytes().into()
}

type StatusRow = (
    Uuid,
    bool,
    bool,
    chrono::DateTime<Utc>,
    Option<chrono::DateTime<Utc>>,
    Option<String>,
    Option<String>,
    Option<String>,
);

async fn status_json(s: &AppState, site: Uuid, can_edit: bool) -> Result<Value, ApiError> {
    let row: Option<StatusRow> = sqlx::query_as(
        "SELECT id,secret_sealed IS NOT NULL,live_mode,created_at,last_event_at,last_event_type,
           last_status,last_error
         FROM stripe_connections WHERE site_id=$1",
    )
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    let Some((id, has_secret, live, created, last_at, last_type, last_status, last_error)) = row
    else {
        return Ok(json!({"connected": false, "canEdit": can_edit}));
    };
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM stripe_pending_refunds WHERE site_id=$1")
            .bind(site)
            .fetch_one(&s.pool)
            .await?;
    Ok(json!({
        "connected": true,
        "canEdit": can_edit,
        "secretConfigured": has_secret,
        "liveMode": live,
        "webhookPath": can_edit.then(|| format!("/api/integrations/stripe/{id}/webhook")),
        "events": ["checkout.session.completed", "checkout.session.async_payment_succeeded",
                   "invoice.paid", "refund.created", "refund.updated"],
        "connectedAt": created,
        "lastEventAt": last_at,
        "lastEventType": last_type,
        "lastStatus": last_status,
        "lastError": last_error,
        "pendingRefunds": pending,
    }))
}

async fn can_edit(s: &AppState, user: Uuid, site: Uuid) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT role::text <> 'viewer' FROM site_memberships WHERE site_id=$1 AND user_id=$2",
    )
    .bind(site)
    .bind(user)
    .fetch_optional(&s.pool)
    .await?
    .unwrap_or(false))
}

async fn status(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let edit = can_edit(&s, u, site).await?;
    Ok(Json(status_json(&s, site, edit).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectBody {
    /// Omitted on the first step, which only issues the endpoint URL.
    #[serde(default)]
    signing_secret: Option<String>,
    #[serde(default)]
    live_mode: bool,
}

async fn connect(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(body): Json<ConnectBody>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let sealed =
        match body.signing_secret.as_deref().map(str::trim) {
            None => None,
            Some(secret) if valid_signing_secret(secret) => Some(
                encrypt_token(&sealing_key(&s.identity_secret), secret)
                    .map_err(|_| ApiError::Internal)?,
            ),
            Some(_) => return Err(ApiError::BadRequest(
                "signingSecret must be a Stripe webhook signing secret (whsec_…), not an API key"
                    .into(),
            )),
        };
    // The endpoint URL stays stable while connected so the Stripe endpoint keeps working when
    // the secret is rotated; disconnecting retires it.
    let changed = sqlx::query(
        "INSERT INTO stripe_connections(site_id,secret_sealed,live_mode) VALUES($1,$2,$3)
         ON CONFLICT(site_id) DO UPDATE SET
           secret_sealed=COALESCE(EXCLUDED.secret_sealed, stripe_connections.secret_sealed),
           live_mode=EXCLUDED.live_mode WHERE stripe_connections.live_mode=EXCLUDED.live_mode",
    )
    .bind(site)
    .bind(&sealed)
    .bind(body.live_mode)
    .execute(&s.pool)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::BadRequest(
            "Disconnect before changing Stripe mode".into(),
        ));
    }
    Ok(Json(status_json(&s, site, true).await?))
}

async fn disconnect(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let mut tx = s.pool.begin().await?;
    sqlx::query("DELETE FROM stripe_connections WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM stripe_pending_refunds WHERE site_id=$1")
        .bind(site)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({"connected": false, "canEdit": true})))
}

fn ack(status: &str, extra: Value) -> Response {
    let mut body = json!({"status": status});
    if let (Some(target), Value::Object(fields)) = (body.as_object_mut(), extra) {
        target.extend(fields);
    }
    (StatusCode::OK, Json(body)).into_response()
}

async fn note(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    site: Uuid,
    kind: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE stripe_connections SET last_event_at=now(), last_event_type=$2, last_status=$3,
           last_error=$4 WHERE site_id=$1",
    )
    .bind(site)
    .bind(kind)
    .bind(status)
    .bind(error)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn webhook(
    State(s): State<AppState>,
    Path(connection): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let mut tx = s.pool.begin().await?;
    let response = receive(&mut tx, &s, connection, headers, body).await?;
    tx.commit().await?;
    Ok(response)
}

// Serialize a connection's deliveries and disconnect so no refund can miss a concurrent sale.
async fn receive(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    connection: Uuid,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let row: Option<(Uuid, Option<String>, bool, bool)> = sqlx::query_as(
        "SELECT c.site_id,c.secret_sealed,c.live_mode,s.revenue_attribution
         FROM stripe_connections c JOIN sites s ON s.id=c.site_id WHERE c.id=$1 FOR UPDATE OF c",
    )
    .bind(connection)
    .fetch_optional(&mut **tx)
    .await?;
    let (site, sealed, live_mode, enabled) = row.ok_or(ApiError::NotFound)?;
    if !s.limiter.check(&format!("stripe-revenue:{connection}")) {
        return Err(ApiError::RateLimited);
    }
    let sealed = sealed.ok_or_else(|| {
        ApiError::BadRequest("paste the endpoint signing secret in Slimlytics first".into())
    })?;
    let secret =
        decrypt_token(&sealing_key(&s.identity_secret), &sealed).map_err(|_| ApiError::Internal)?;
    let signature = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_webhook_signature(
        &body,
        signature,
        &secret,
        Utc::now().timestamp(),
        SIGNATURE_TOLERANCE_SECONDS,
    ) {
        return Err(ApiError::BadRequest("invalid Stripe signature".into()));
    }
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest("invalid Stripe event".into()))?;
    let kind = event["type"]
        .as_str()
        .unwrap_or("unknown")
        .chars()
        .take(64)
        .collect::<String>();

    let mut mapped = map_event(&event, live_mode);
    if !live_mode {
        if let Mapped::Sale(input) | Mapped::Refund(input) = &mut mapped {
            input.idempotency_key.insert_str(0, "test:");
            if let Some(of) = &mut input.refund_of {
                of.insert_str(0, "test:");
            }
        }
    }
    let mut warning = None;
    let response = match mapped {
        Mapped::Ignored(reason) => {
            note(tx, site, &kind, "ignored", None).await?;
            return Ok(ack("ignored", json!({"reason": reason})));
        }
        Mapped::Sale(input) => {
            let payment = input.idempotency_key.clone();
            let outcome = record_or_reject(tx, s, site, enabled, input, !live_mode).await?;
            if matches!(
                outcome,
                Ok(Outcome::Created { .. }) | Ok(Outcome::Duplicate { .. })
            ) {
                warning = apply_pending(tx, s, site, enabled, &payment, !live_mode).await?;
            }
            outcome
        }
        Mapped::Refund(input) => {
            let held = (
                input.idempotency_key.clone(),
                input.refund_of.clone().unwrap_or_default(),
                input.amount,
                input.currency.clone(),
                input.occurred_at,
            );
            match record_or_reject(tx, s, site, enabled, input, !live_mode).await? {
                Ok(Outcome::UnknownSale) => {
                    let (key, of, amount, currency, at) = held;
                    sqlx::query(
                        "INSERT INTO stripe_pending_refunds(site_id,idempotency_key,refund_of,amount,currency,occurred_at)
                         VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
                    )
                    .bind(site)
                    .bind(&key)
                    .bind(&of)
                    .bind(amount)
                    .bind(&currency)
                    .bind(at.unwrap_or_else(Utc::now))
                    .execute(&mut **tx)
                    .await?;
                    note(tx, site, &kind, "deferred", None).await?;
                    return Ok(ack(
                        "deferred",
                        json!({"reason": "the refunded sale has not been received yet"}),
                    ));
                }
                other => other,
            }
        }
    };
    Ok(match response {
        Ok(Outcome::Created { id, channel }) => {
            note(tx, site, &kind, "recorded", warning.as_deref()).await?;
            ack("recorded", json!({"id": id, "channel": channel}))
        }
        Ok(Outcome::Duplicate { id, channel }) => {
            note(tx, site, &kind, "duplicate", warning.as_deref()).await?;
            ack("duplicate", json!({"id": id, "channel": channel}))
        }
        Ok(Outcome::Conflict) => {
            let error = "event conflicts with an earlier event for the same payment";
            note(tx, site, &kind, "rejected", Some(error)).await?;
            ack("rejected", json!({"reason": error}))
        }
        Ok(Outcome::UnknownSale) => ack("ignored", json!({})),
        // Permanent validation failures are acknowledged so Stripe stops retrying; the
        // reason is shown in setup status.
        Err(error) => {
            note(tx, site, &kind, "rejected", Some(&error)).await?;
            ack("rejected", json!({"reason": error}))
        }
    })
}

/// Records through the shared pipeline, turning validation errors into `Err(reason)` while
/// propagating infrastructure failures (so Stripe retries them).
async fn record_or_reject(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    site: Uuid,
    enabled: bool,
    input: ConversionInput,
    sandbox: bool,
) -> Result<Result<Outcome, String>, ApiError> {
    match record(tx, s, site, enabled, input, Source::Stripe { sandbox }).await {
        Ok(outcome) => Ok(Ok(outcome)),
        Err(ApiError::BadRequest(reason)) => Ok(Err(reason)),
        Err(other) => Err(other),
    }
}

/// Applies refunds that arrived before `payment`'s sale.
async fn apply_pending(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    site: Uuid,
    enabled: bool,
    payment: &str,
    sandbox: bool,
) -> Result<Option<String>, ApiError> {
    let mut warning = None;
    let held: Vec<(String, f64, String, chrono::DateTime<Utc>)> = sqlx::query_as(
        "SELECT idempotency_key,amount,currency,occurred_at FROM stripe_pending_refunds
         WHERE site_id=$1 AND refund_of=$2 ORDER BY occurred_at, idempotency_key",
    )
    .bind(site)
    .bind(payment)
    .fetch_all(&mut **tx)
    .await?;
    for (key, amount, currency, at) in held {
        let input = ConversionInput {
            idempotency_key: key.clone(),
            kind: Some("refund".into()),
            event_name: None,
            amount,
            currency,
            occurred_at: Some(at),
            customer_id: None,
            client_ip: None,
            user_agent: None,
            refund_of: Some(payment.to_owned()),
        };
        // Whatever the outcome (recorded, duplicate or a rule violation), the hold is done.
        if let Err(reason) = record_or_reject(tx, s, site, enabled, input, sandbox).await? {
            warning = Some(format!("Held refund rejected: {reason}"));
        }
        sqlx::query("DELETE FROM stripe_pending_refunds WHERE site_id=$1 AND idempotency_key=$2")
            .bind(site)
            .bind(&key)
            .execute(&mut **tx)
            .await?;
    }
    Ok(warning)
}
