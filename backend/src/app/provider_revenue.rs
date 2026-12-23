//! Opt-in billing-provider adapters (Stripe, Paddle, Lemon Squeezy, RevenueCat): per-site setup
//! status, connect and disconnect, and the authenticated webhook receivers that feed
//! `revenue_attribution_routes::record`. Slimlytics never stores a provider API key and never
//! calls a provider. Mapping lives in `crate::stripe_revenue`, `crate::paddle_revenue`,
//! `crate::lemonsqueezy_revenue` and `crate::revenuecat_revenue`.
use super::revenue_attribution_routes::{record, Outcome, Source};
use super::*;
use crate::revenue::ConversionInput;
use crate::stripe_revenue::Mapped;
use axum::body::Bytes;

pub(super) fn routes() -> Router<AppState> {
    let mut router = Router::new();
    for p in [
        Provider::Stripe,
        Provider::Paddle,
        Provider::LemonSqueezy,
        Provider::RevenueCat,
    ] {
        router = router
            .route(
                &format!("/api/sites/{{site_id}}/integrations/{}", p.name()),
                get(move |s, u, site| status(p, s, u, site))
                    .put(move |s, u, site, body| connect(p, s, u, site, body))
                    .delete(move |s, u, site| disconnect(p, s, u, site)),
            )
            .route(
                &format!("/api/integrations/{}/{{connection}}/webhook", p.name()),
                post(move |s, c, h, b| webhook(p, s, c, h, b)),
            );
    }
    router
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Provider {
    Stripe,
    Paddle,
    LemonSqueezy,
    RevenueCat,
}

impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::Paddle => "paddle",
            Self::LemonSqueezy => "lemonsqueezy",
            Self::RevenueCat => "revenuecat",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Stripe => "Stripe",
            Self::Paddle => "Paddle",
            Self::LemonSqueezy => "Lemon Squeezy",
            Self::RevenueCat => "RevenueCat",
        }
    }
    /// Static table name; never derived from input.
    fn connections(self) -> &'static str {
        match self {
            Self::Stripe => "stripe_connections",
            Self::Paddle => "paddle_connections",
            Self::LemonSqueezy => "lemonsqueezy_connections",
            Self::RevenueCat => "revenuecat_connections",
        }
    }
    fn events(self) -> &'static [&'static str] {
        match self {
            Self::Stripe => &[
                "checkout.session.completed",
                "checkout.session.async_payment_succeeded",
                "invoice.paid",
                "refund.created",
                "refund.updated",
            ],
            Self::Paddle => crate::paddle_revenue::EVENTS,
            Self::LemonSqueezy => crate::lemonsqueezy_revenue::EVENTS,
            Self::RevenueCat => crate::revenuecat_revenue::EVENTS,
        }
    }
    fn sealing_key(self, identity_secret: &[u8]) -> [u8; 32] {
        use hmac::{Hmac, KeyInit, Mac};
        let mut mac =
            Hmac::<sha2::Sha256>::new_from_slice(identity_secret).expect("HMAC accepts any key");
        mac.update(match self {
            Self::Stripe => b"slimlytics-stripe-revenue-signing-secret".as_slice(),
            Self::Paddle => b"slimlytics-paddle-revenue-secret-key".as_slice(),
            Self::LemonSqueezy => b"slimlytics-lemonsqueezy-revenue-signing-secret".as_slice(),
            Self::RevenueCat => b"slimlytics-revenuecat-revenue-authorization".as_slice(),
        });
        mac.finalize().into_bytes().into()
    }
    fn valid_secret(self, secret: &str) -> bool {
        match self {
            Self::Stripe => crate::stripe_revenue::valid_signing_secret(secret),
            Self::Paddle => crate::paddle_revenue::valid_secret_key(secret),
            Self::LemonSqueezy => crate::lemonsqueezy_revenue::valid_signing_secret(secret),
            Self::RevenueCat => crate::revenuecat_revenue::valid_authorization(secret),
        }
    }
    fn invalid_secret_message(self) -> &'static str {
        match self {
            Self::Stripe => {
                "signingSecret must be a Stripe webhook signing secret (whsec_…), not an API key"
            }
            Self::Paddle => {
                "secretKey must be a Paddle notification destination secret key, not an API key"
            }
            Self::LemonSqueezy => {
                "signingSecret must be the Lemon Squeezy webhook signing secret (16-40 characters), not an API key"
            }
            Self::RevenueCat => {
                "authorizationHeader must be a random value of 32-256 characters, not a RevenueCat API key"
            }
        }
    }
    fn verify(self, headers: &HeaderMap, body: &[u8], secret: &str) -> bool {
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
        };
        let now = Utc::now().timestamp();
        match self {
            Self::Stripe => crate::billing::verify_webhook_signature(
                body,
                header("stripe-signature"),
                secret,
                now,
                crate::stripe_revenue::SIGNATURE_TOLERANCE_SECONDS,
            ),
            Self::Paddle => crate::paddle_revenue::verify_signature(
                body,
                header("paddle-signature"),
                secret,
                now,
                crate::paddle_revenue::SIGNATURE_TOLERANCE_SECONDS,
            ),
            Self::LemonSqueezy => {
                crate::lemonsqueezy_revenue::verify_signature(body, header("x-signature"), secret)
            }
            Self::RevenueCat => {
                crate::revenuecat_revenue::verify_authorization(header("authorization"), secret)
            }
        }
    }
    fn event_type(self, event: &Value) -> String {
        let field = match self {
            Self::Stripe => &event["type"],
            Self::Paddle => &event["event_type"],
            Self::LemonSqueezy => &event["meta"]["event_name"],
            Self::RevenueCat => &event["event"]["type"],
        };
        field
            .as_str()
            .unwrap_or("unknown")
            .chars()
            .take(64)
            .collect()
    }
    fn map(self, event: &Value, live_mode: bool) -> Mapped {
        match self {
            Self::Stripe => crate::stripe_revenue::map_event(event, live_mode),
            Self::Paddle => crate::paddle_revenue::map_event(event),
            Self::LemonSqueezy => crate::lemonsqueezy_revenue::map_event(event, live_mode),
            Self::RevenueCat => crate::revenuecat_revenue::map_event(event, live_mode),
        }
    }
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

async fn status_json(
    p: Provider,
    s: &AppState,
    site: Uuid,
    can_edit: bool,
) -> Result<Value, ApiError> {
    let row: Option<StatusRow> = sqlx::query_as(&format!(
        "SELECT id,secret_sealed IS NOT NULL,live_mode,created_at,last_event_at,last_event_type,
           last_status,last_error
         FROM {} WHERE site_id=$1",
        p.connections()
    ))
    .bind(site)
    .fetch_optional(&s.pool)
    .await?;
    let Some((id, has_secret, live, created, last_at, last_type, last_status, last_error)) = row
    else {
        return Ok(json!({"connected": false, "canEdit": can_edit}));
    };
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM revenue_pending_refunds WHERE site_id=$1 AND provider=$2",
    )
    .bind(site)
    .bind(p.name())
    .fetch_one(&s.pool)
    .await?;
    Ok(json!({
        "connected": true,
        "canEdit": can_edit,
        "secretConfigured": has_secret,
        "liveMode": live,
        "webhookPath": can_edit.then(|| format!("/api/integrations/{}/{id}/webhook", p.name())),
        "events": p.events(),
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
    p: Provider,
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let edit = can_edit(&s, u, site).await?;
    Ok(Json(status_json(p, &s, site, edit).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectBody {
    /// Omitted on the first step, which only issues the endpoint URL. Stripe calls it a
    /// signing secret, Paddle a secret key, RevenueCat an authorization header value.
    #[serde(default, alias = "secretKey")]
    signing_secret: Option<String>,
    authorization_header: Option<String>,
    #[serde(default)]
    live_mode: bool,
}

async fn connect(
    p: Provider,
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(body): Json<ConnectBody>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let value = match (p, body.authorization_header, body.signing_secret) {
        (Provider::RevenueCat, value, None) => value,
        (Provider::RevenueCat, _, Some(_)) | (_, Some(_), _) => {
            return Err(ApiError::BadRequest(p.invalid_secret_message().into()));
        }
        (_, None, value) => value,
    };
    let sealed = match value.as_deref().map(str::trim) {
        None => None,
        Some(secret) if p.valid_secret(secret) => Some(
            encrypt_token(&p.sealing_key(&s.identity_secret), secret)
                .map_err(|_| ApiError::Internal)?,
        ),
        Some(_) => return Err(ApiError::BadRequest(p.invalid_secret_message().into())),
    };
    // The endpoint URL stays stable while connected so the provider endpoint keeps working
    // when the secret is rotated; disconnecting retires it.
    let table = p.connections();
    let changed = sqlx::query(&format!(
        "INSERT INTO {table}(site_id,secret_sealed,live_mode) VALUES($1,$2,$3)
         ON CONFLICT(site_id) DO UPDATE SET
           secret_sealed=COALESCE(EXCLUDED.secret_sealed, {table}.secret_sealed),
           live_mode=EXCLUDED.live_mode WHERE {table}.live_mode=EXCLUDED.live_mode"
    ))
    .bind(site)
    .bind(&sealed)
    .bind(body.live_mode)
    .execute(&s.pool)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::BadRequest(format!(
            "Disconnect before changing {} mode",
            p.label()
        )));
    }
    Ok(Json(status_json(p, &s, site, true).await?))
}

async fn disconnect(
    p: Provider,
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let mut tx = s.pool.begin().await?;
    sqlx::query(&format!("DELETE FROM {} WHERE site_id=$1", p.connections()))
        .bind(site)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM revenue_pending_refunds WHERE site_id=$1 AND provider=$2")
        .bind(site)
        .bind(p.name())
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
    p: Provider,
    site: Uuid,
    kind: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), ApiError> {
    sqlx::query(&format!(
        "UPDATE {} SET last_event_at=now(), last_event_type=$2, last_status=$3,
           last_error=$4 WHERE site_id=$1",
        p.connections()
    ))
    .bind(site)
    .bind(kind)
    .bind(status)
    .bind(error)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn webhook(
    p: Provider,
    State(s): State<AppState>,
    Path(connection): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let mut tx = s.pool.begin().await?;
    let response = receive(&mut tx, p, &s, connection, headers, body).await?;
    tx.commit().await?;
    Ok(response)
}

/// Pipeline context for one delivery.
struct Delivery {
    p: Provider,
    site: Uuid,
    enabled: bool,
    sandbox: bool,
}

// Serialize a connection's deliveries and disconnect so no refund can miss a concurrent sale.
async fn receive(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    p: Provider,
    s: &AppState,
    connection: Uuid,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let row: Option<(Uuid, Option<String>, bool, bool)> = sqlx::query_as(&format!(
        "SELECT c.site_id,c.secret_sealed,c.live_mode,s.revenue_attribution
         FROM {} c JOIN sites s ON s.id=c.site_id WHERE c.id=$1 FOR UPDATE OF c",
        p.connections()
    ))
    .bind(connection)
    .fetch_optional(&mut **tx)
    .await?;
    let (site, sealed, live_mode, enabled) = row.ok_or(ApiError::NotFound)?;
    if !s
        .limiter
        .check(&format!("{}-revenue:{connection}", p.name()))
    {
        return Err(ApiError::RateLimited);
    }
    let sealed = sealed.ok_or_else(|| {
        ApiError::BadRequest("paste the endpoint secret in Slimlytics first".into())
    })?;
    let secret = decrypt_token(&p.sealing_key(&s.identity_secret), &sealed)
        .map_err(|_| ApiError::Internal)?;
    if !p.verify(&headers, &body, &secret) {
        return Err(ApiError::BadRequest(format!(
            "invalid {} signature",
            p.label()
        )));
    }
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest(format!("invalid {} event", p.label())))?;
    let kind = p.event_type(&event);
    let d = Delivery {
        p,
        site,
        enabled,
        sandbox: !live_mode,
    };

    let mut mapped = p.map(&event, live_mode);
    if d.sandbox {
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
            note(tx, p, site, &kind, "ignored", None).await?;
            return Ok(ack("ignored", json!({"reason": reason})));
        }
        Mapped::Sale(input) => {
            let payment = input.idempotency_key.clone();
            let outcome = record_or_reject(tx, s, &d, input).await?;
            if matches!(
                outcome,
                Ok(Outcome::Created { .. }) | Ok(Outcome::Duplicate { .. })
            ) {
                warning = apply_pending(tx, s, &d, &payment).await?;
            }
            outcome
        }
        Mapped::Refund(mut input) => {
            let held = (
                input.idempotency_key.clone(),
                input.refund_of.clone().unwrap_or_default(),
                input.amount,
                input.currency.clone(),
                input.occurred_at,
            );
            if !cumulative_to_delta(tx, &d, &mut input).await? {
                note(tx, p, site, &kind, "ignored", None).await?;
                return Ok(ack(
                    "ignored",
                    json!({"reason": "an equal or larger refund total was already recorded"}),
                ));
            }
            match record_or_reject(tx, s, &d, input).await? {
                Ok(Outcome::UnknownSale) => {
                    let (key, of, amount, currency, at) = held;
                    sqlx::query(
                        "INSERT INTO revenue_pending_refunds(site_id,idempotency_key,refund_of,amount,currency,occurred_at,provider)
                         VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING",
                    )
                    .bind(site)
                    .bind(&key)
                    .bind(&of)
                    .bind(amount)
                    .bind(&currency)
                    .bind(at.unwrap_or_else(Utc::now))
                    .bind(p.name())
                    .execute(&mut **tx)
                    .await?;
                    note(tx, p, site, &kind, "deferred", None).await?;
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
            note(tx, p, site, &kind, "recorded", warning.as_deref()).await?;
            ack("recorded", json!({"id": id, "channel": channel}))
        }
        Ok(Outcome::Duplicate { id, channel }) => {
            note(tx, p, site, &kind, "duplicate", warning.as_deref()).await?;
            ack("duplicate", json!({"id": id, "channel": channel}))
        }
        Ok(Outcome::Conflict) => {
            let error = "event conflicts with an earlier event for the same payment";
            note(tx, p, site, &kind, "rejected", Some(error)).await?;
            ack("rejected", json!({"reason": error}))
        }
        Ok(Outcome::UnknownSale) => ack("ignored", json!({})),
        // Permanent validation failures are acknowledged so the provider stops retrying; the
        // reason is shown in setup status.
        Err(error) => {
            note(tx, p, site, &kind, "rejected", Some(&error)).await?;
            ack("rejected", json!({"reason": error}))
        }
    })
}

/// Records through the shared pipeline, turning validation errors into `Err(reason)` while
/// propagating infrastructure failures (so the provider retries them).
async fn record_or_reject(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    d: &Delivery,
    input: ConversionInput,
) -> Result<Result<Outcome, String>, ApiError> {
    let source = Source::Provider {
        sandbox: d.sandbox,
        mutable_timestamp: d.p == Provider::Paddle && input.refund_of.is_some(),
    };
    match record(tx, s, d.site, d.enabled, input, source).await {
        Ok(outcome) => Ok(Ok(outcome)),
        Err(ApiError::BadRequest(reason)) => Ok(Err(reason)),
        Err(other) => Err(other),
    }
}

/// Applies refunds that arrived before `payment`'s sale.
async fn apply_pending(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    d: &Delivery,
    payment: &str,
) -> Result<Option<String>, ApiError> {
    let mut warning = None;
    let held: Vec<(String, f64, String, chrono::DateTime<Utc>)> = sqlx::query_as(
        "SELECT idempotency_key,amount,currency,occurred_at FROM revenue_pending_refunds
         WHERE site_id=$1 AND provider=$2 AND refund_of=$3 ORDER BY occurred_at, idempotency_key",
    )
    .bind(d.site)
    .bind(d.p.name())
    .bind(payment)
    .fetch_all(&mut **tx)
    .await?;
    for (key, amount, currency, at) in held {
        let mut input = ConversionInput {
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
        if cumulative_to_delta(tx, d, &mut input).await? {
            if let Err(reason) = record_or_reject(tx, s, d, input).await? {
                warning = Some(format!("Held refund rejected: {reason}"));
            }
        }
        sqlx::query(
            "DELETE FROM revenue_pending_refunds WHERE site_id=$1 AND provider=$2 AND idempotency_key=$3",
        )
        .bind(d.site)
        .bind(d.p.name())
        .bind(&key)
        .execute(&mut **tx)
        .await?;
    }
    Ok(warning)
}

/// Lemon Squeezy refund webhooks carry the cumulative refunded total. Rewrites `input.amount`
/// to the part not yet recorded for the sale; returns `false` when nothing is left to add
/// (a late, smaller total). A redelivery keeps its originally recorded amount so it stays a
/// duplicate. Other providers report each refund separately and pass through unchanged.
async fn cumulative_to_delta(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    d: &Delivery,
    input: &mut ConversionInput,
) -> Result<bool, ApiError> {
    if d.p != Provider::LemonSqueezy {
        return Ok(true);
    }
    let recorded: Option<f64> = sqlx::query_scalar(
        "SELECT amount::float8 FROM revenue_conversions WHERE site_id=$1 AND idempotency_key=$2",
    )
    .bind(d.site)
    .bind(&input.idempotency_key)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(amount) = recorded {
        input.amount = amount;
        return Ok(true);
    }
    // Deliveries for a connection are serialized by `receive`, so two totals cannot both
    // add the same difference. Compared in numeric so rounding matches what is stored. With no sale yet the sum is
    // zero and the cumulative total is held as-is.
    let delta: f64 = sqlx::query_scalar(
        "SELECT (round($3::float8::numeric,4) - COALESCE(sum(r.amount),0))::float8
         FROM revenue_conversions sale JOIN revenue_conversions r ON r.refund_of=sale.id
         WHERE sale.site_id=$1 AND sale.idempotency_key=$2 AND sale.kind='conversion'
           AND sale.sandbox=$4",
    )
    .bind(d.site)
    .bind(input.refund_of.as_deref().unwrap_or_default())
    .bind(input.amount)
    .bind(d.sandbox)
    .fetch_one(&mut **tx)
    .await?;
    if delta <= 0.0 {
        return Ok(false);
    }
    input.amount = delta;
    Ok(true)
}
