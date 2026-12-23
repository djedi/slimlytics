//! Opt-in daily briefings and weekly email reports (#145): the caller's settings, preview,
//! delivery history and retry, the public one-click unsubscribe, and the two workers that queue
//! and send emails. Content is built only from sites the recipient is a member of at the time.
use super::branding_routes::{fetch_brand, require_group, Brand};
use super::*;
use crate::alerts::{retry_delay, DeliverySummary, MAX_ATTEMPTS};
use crate::branding::{compose_client, LOGO_CID};
use crate::briefings::{
    self as b, Briefing, Cadence, InlineImage, Mailer, OutgoingEmail, Record, SeoItem, SiteDigest,
    Summarizer,
};
use chrono::Weekday;
use chrono_tz::Tz;
use sha2::{Digest, Sha256};

/// Sites summarised per email; the rest are counted and linked.
const MAX_SITES: usize = 25;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/account/briefings", get(list))
        .route("/api/account/briefings/verification", post(verify_email))
        .route("/api/account/briefings/{cadence}", put(save))
        .route("/api/account/briefings/{cadence}/preview", get(preview))
        .route(
            "/api/account/briefings/deliveries/{delivery_id}/retry",
            post(retry),
        )
        .route("/api/briefings/unsubscribe", post(unsubscribe))
        // White-label reports on one portfolio (#161): same schedule, outbox and unsubscribe.
        .route("/api/portfolios/{group_id}/reports", get(list_client))
        .route(
            "/api/portfolios/{group_id}/reports/{cadence}",
            put(save_client),
        )
        .route(
            "/api/portfolios/{group_id}/reports/{cadence}/preview",
            get(preview_client),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscriptionInput {
    enabled: Option<bool>,
    timezone: Option<String>,
    send_hour: Option<i16>,
    weekday: Option<i16>,
    ai_summary: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerificationInput {
    code: Option<String>,
}

const VERIFICATION_TTL_MINUTES: i64 = 15;
const VERIFICATION_REQUEST_LIMIT: i64 = 3;
const VERIFICATION_REQUEST_WINDOW_MINUTES: i64 = 15;
const VERIFICATION_ATTEMPT_LIMIT: i16 = 5;

fn verification_hash(code: &str) -> String {
    Sha256::digest(code.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

type SubscriptionRow = (
    Uuid,
    String,
    bool,
    String,
    i16,
    i16,
    bool,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

const SUBSCRIPTION_SELECT: &str = "SELECT id,cadence,enabled,timezone,send_hour,weekday,
    ai_summary,next_run_at,last_sent_at FROM briefing_subscriptions";

fn subscription_json(cadence: Cadence, row: Option<&SubscriptionRow>) -> Value {
    match row {
        Some(r) => json!({
            "cadence": r.1, "enabled": r.2, "timezone": r.3, "sendHour": r.4,
            "weekday": r.5, "aiSummary": r.6, "nextRunAt": r.7, "lastSentAt": r.8,
        }),
        None => json!({
            "cadence": cadence.as_str(), "enabled": false, "timezone": "UTC", "sendHour": 8,
            "weekday": 1, "aiSummary": false, "nextRunAt": null, "lastSentAt": null,
        }),
    }
}

/// Briefings go to the account's own address, so they are managed from a signed-in session.
fn session_only(caller: &Caller) -> Result<(), ApiError> {
    if caller.token_scopes.is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn parse_cadence(value: &str) -> Result<Cadence, ApiError> {
    Cadence::parse(value).ok_or(ApiError::NotFound)
}

fn parse_tz(value: &str) -> Option<Tz> {
    value.parse::<Tz>().ok()
}

async fn verified_email(pool: &PgPool, user: Uuid, email: &str) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM briefing_email_verifications WHERE user_id=$1 AND email=$2
         AND verified_at IS NOT NULL)",
    )
    .bind(user)
    .bind(email)
    .fetch_one(pool)
    .await?)
}

/// Requests or consumes an address confirmation. Codes are never stored in clear text, and both
/// paths run under an account lock so a confirmation cannot race an email-address change.
async fn verify_email(
    State(state): State<AppState>,
    caller: Caller,
    Json(input): Json<VerificationInput>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let mut tx = state.pool.begin().await?;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(caller.user_id)
        .fetch_one(&mut *tx)
        .await?;
    if let Some(code) = input.code {
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ApiError::BadRequest("code must be six digits".into()));
        }
        let updated: Option<bool> = sqlx::query_scalar(
            "UPDATE briefing_email_verifications SET verified_at=now()
             WHERE id=(SELECT id FROM briefing_email_verifications WHERE user_id=$1 AND email=$2
               AND verified_at IS NULL AND expires_at>now() AND attempts<$3
               ORDER BY requested_at DESC LIMIT 1 FOR UPDATE)
               AND code_hash=$4 RETURNING true",
        )
        .bind(caller.user_id)
        .bind(&email)
        .bind(VERIFICATION_ATTEMPT_LIMIT)
        .bind(verification_hash(code))
        .fetch_optional(&mut *tx)
        .await?;
        if updated.is_none() {
            sqlx::query(
                "UPDATE briefing_email_verifications SET attempts=attempts+1 WHERE id=(
                   SELECT id FROM briefing_email_verifications WHERE user_id=$1 AND email=$2
                   AND verified_at IS NULL AND expires_at>now() AND attempts<$3
                   ORDER BY requested_at DESC LIMIT 1 FOR UPDATE)",
            )
            .bind(caller.user_id)
            .bind(&email)
            .bind(VERIFICATION_ATTEMPT_LIMIT)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Err(ApiError::BadRequest(
                "invalid or expired confirmation code".into(),
            ));
        }
        tx.commit().await?;
        return Ok(Json(json!({"verified": true})));
    }
    let verified: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM briefing_email_verifications WHERE user_id=$1 AND email=$2
         AND verified_at IS NOT NULL)",
    )
    .bind(caller.user_id)
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    if verified {
        tx.commit().await?;
        return Ok(Json(json!({"verified": true})));
    }
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM briefing_email_verifications WHERE user_id=$1
         AND requested_at>now()-make_interval(mins=>$2)",
    )
    .bind(caller.user_id)
    .bind(VERIFICATION_REQUEST_WINDOW_MINUTES as i32)
    .fetch_one(&mut *tx)
    .await?;
    if recent >= VERIFICATION_REQUEST_LIMIT {
        return Err(ApiError::RateLimited);
    }
    let config = state
        .briefing_email
        .clone()
        .ok_or_else(|| ApiError::BadRequest("Email delivery is not configured".into()))?;
    sqlx::query("UPDATE briefing_email_verifications SET expires_at=now() WHERE user_id=$1 AND verified_at IS NULL AND expires_at>now()")
        .bind(caller.user_id).execute(&mut *tx).await?;
    let code = format!("{:06}", rand::random::<u32>() % 1_000_000);
    sqlx::query(
        "INSERT INTO briefing_email_verifications(user_id,email,code_hash,expires_at)
                 VALUES($1,$2,$3,now()+make_interval(mins=>$4))",
    )
    .bind(caller.user_id)
    .bind(&email)
    .bind(verification_hash(&code))
    .bind(VERIFICATION_TTL_MINUTES as i32)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // Release the account lock before network I/O; failed sends count against the request limit.
    b::SmtpMailer { config }.send(&OutgoingEmail {
        to: email,
        subject: "Verify your Slimlytics report address".into(),
        text: format!("Verification code: {code} (valid for 15 minutes). If you did not request email reports, ignore this message. Do not share this code."),
        unsubscribe_url: String::new(),
        message_id: format!("{}@slimlytics", Uuid::new_v4()),
        ..Default::default()
    }).await.map_err(|_| ApiError::Internal)?;
    Ok(Json(json!({"verified": false})))
}

async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let user = caller.user_id;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1")
        .bind(user)
        .fetch_one(&state.pool)
        .await?;
    let subscriptions = both_cadences(&state.pool, user, None).await?;
    type DeliveryRow = (
        Uuid,
        String,
        String,
        String,
        i32,
        Option<String>,
        bool,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        DateTime<Utc>,
        Option<String>,
    );
    let deliveries: Vec<DeliveryRow> = sqlx::query_as(
        "SELECT d.id,s.cadence,d.subject,d.status,d.attempts,d.last_error,d.ai_summary,
           d.created_at,d.delivered_at,d.next_attempt_at,d.brand_name
         FROM briefing_deliveries d JOIN briefing_subscriptions s ON s.id=d.subscription_id
         WHERE d.user_id=$1 ORDER BY d.created_at DESC,d.id LIMIT 20",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "email": email,
        "emailVerified": verified_email(&state.pool, user, &email).await?,
        "emailAvailable": state.briefing_email.is_some(),
        "aiAvailable": state.briefing_ai,
        "subscriptions": subscriptions,
        "deliveries": deliveries.into_iter().map(delivery_json).collect::<Vec<_>>(),
    })))
}

#[allow(clippy::type_complexity)]
fn delivery_json(
    d: (
        Uuid,
        String,
        String,
        String,
        i32,
        Option<String>,
        bool,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        DateTime<Utc>,
        Option<String>,
    ),
) -> Value {
    json!({
        "id": d.0, "cadence": d.1, "subject": d.2, "status": d.3, "attempts": d.4,
        "lastError": d.5, "aiSummary": d.6, "createdAt": d.7, "deliveredAt": d.8,
        "nextAttemptAt": d.9, "brandName": d.10,
    })
}

/// Both cadences for the account's own reports, or for one portfolio's client reports.
async fn both_cadences(
    pool: &PgPool,
    user: Uuid,
    portfolio: Option<Uuid>,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<SubscriptionRow> = sqlx::query_as(&format!(
        "{SUBSCRIPTION_SELECT} WHERE user_id=$1 AND portfolio_id IS NOT DISTINCT FROM $2"
    ))
    .bind(user)
    .bind(portfolio)
    .fetch_all(pool)
    .await?;
    Ok([Cadence::Daily, Cadence::Weekly]
        .into_iter()
        .map(|c| subscription_json(c, rows.iter().find(|r| r.1 == c.as_str())))
        .collect())
}

/// The caller's own branding; another user's portfolio looks like a missing one.
async fn client_brand(pool: &PgPool, user: Uuid, group: Uuid) -> Result<Brand, ApiError> {
    require_group(pool, user, group).await?;
    fetch_brand(pool, user, group)
        .await?
        .ok_or_else(|| ApiError::BadRequest("set up this portfolio's branding first".into()))
}

async fn portfolio_site_ids(pool: &PgPool, user: Uuid, group: Uuid) -> Result<Vec<Uuid>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT site_id FROM portfolio_sites WHERE portfolio_id=$1 AND user_id=$2",
    )
    .bind(group)
    .bind(user)
    .fetch_all(pool)
    .await?)
}

async fn list_client(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let user = caller.user_id;
    require_group(&state.pool, user, group).await?;
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1")
        .bind(user)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(json!({
        "email": email,
        "emailVerified": verified_email(&state.pool, user, &email).await?,
        "emailAvailable": state.briefing_email.is_some(),
        "subscriptions": both_cadences(&state.pool, user, Some(group)).await?,
    })))
}

async fn save_client(
    State(state): State<AppState>,
    caller: Caller,
    Path((group, cadence)): Path<(Uuid, String)>,
    Json(input): Json<SubscriptionInput>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    client_brand(&state.pool, caller.user_id, group).await?;
    if input.ai_summary == Some(true) {
        return Err(ApiError::BadRequest(
            "client reports do not include AI summaries".into(),
        ));
    }
    save_subscription(&state, caller.user_id, &cadence, Some(group), input).await
}

async fn preview_client(
    State(state): State<AppState>,
    caller: Caller,
    Path((group, cadence)): Path<(Uuid, String)>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let user = caller.user_id;
    let cadence = parse_cadence(&cadence)?;
    let brand = client_brand(&state.pool, user, group).await?;
    let timezone: Option<String> = sqlx::query_scalar(
        "SELECT timezone FROM briefing_subscriptions
         WHERE user_id=$1 AND cadence=$2 AND portfolio_id=$3",
    )
    .bind(user)
    .bind(cadence.as_str())
    .bind(group)
    .fetch_optional(&state.pool)
    .await?;
    let sites = portfolio_site_ids(&state.pool, user, group).await?;
    let briefing = scoped_briefing(
        &state.pool,
        user,
        cadence,
        timezone.as_deref().unwrap_or("UTC"),
        Utc::now(),
        None,
        Some(&sites),
    )
    .await?;
    let content = compose_client(
        &briefing,
        &brand.email(),
        &format!("{}/unsubscribe?token=preview", state.public_url),
    );
    // A browser cannot resolve the email's inline attachment, so the preview embeds the logo.
    let html = match brand.logo_url() {
        Some(url) => content.html.replace(&format!("cid:{LOGO_CID}"), &url),
        None => content.html,
    };
    Ok(Json(json!({
        "cadence": cadence.as_str(),
        "period": {"from": briefing.from, "to": briefing.to, "timezone": briefing.timezone},
        "subject": content.subject,
        "text": content.text,
        "html": html,
    })))
}

async fn save(
    State(state): State<AppState>,
    caller: Caller,
    Path(cadence): Path<String>,
    Json(input): Json<SubscriptionInput>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    save_subscription(&state, caller.user_id, &cadence, None, input).await
}

/// Saves the account's own report or, with `portfolio`, a branded report on that portfolio.
async fn save_subscription(
    state: &AppState,
    user: Uuid,
    cadence: &str,
    portfolio: Option<Uuid>,
    input: SubscriptionInput,
) -> Result<Json<Value>, ApiError> {
    let cadence = parse_cadence(cadence)?;
    let mut tx = state.pool.begin().await?;
    // First saves have no subscription row to lock. Serialize on the owner before
    // reading defaults so concurrent partial updates see the prior commit.
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    let existing: Option<SubscriptionRow> = sqlx::query_as(&format!(
        "{SUBSCRIPTION_SELECT} WHERE user_id=$1 AND cadence=$2
           AND portfolio_id IS NOT DISTINCT FROM $3 FOR UPDATE"
    ))
    .bind(user)
    .bind(cadence.as_str())
    .bind(portfolio)
    .fetch_optional(&mut *tx)
    .await?;
    let e = existing.as_ref();
    let enabled = input.enabled.or(e.map(|r| r.2)).unwrap_or(false);
    let timezone = input
        .timezone
        .map(|t| t.trim().to_owned())
        .or(e.map(|r| r.3.clone()))
        .unwrap_or_else(|| "UTC".into());
    let send_hour = input.send_hour.or(e.map(|r| r.4)).unwrap_or(8);
    let weekday = input.weekday.or(e.map(|r| r.5)).unwrap_or(1);
    let ai_summary = input.ai_summary.or(e.map(|r| r.6)).unwrap_or(false);
    let tz = parse_tz(&timezone)
        .ok_or_else(|| ApiError::BadRequest("timezone must be an IANA time zone".into()))?;
    if !(0..=23).contains(&send_hour) {
        return Err(ApiError::BadRequest("sendHour must be 0-23".into()));
    }
    let day = b::weekday_from_iso(weekday)
        .ok_or_else(|| ApiError::BadRequest("weekday must be 1 (Monday) to 7 (Sunday)".into()))?;
    if enabled && state.briefing_email.is_none() {
        return Err(ApiError::BadRequest(
            "email delivery is not configured on this server".into(),
        ));
    }
    if enabled {
        let confirmed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM briefing_email_verifications v JOIN users u ON u.id=v.user_id
             WHERE v.user_id=$1 AND v.email=u.email AND v.verified_at IS NOT NULL)",
        )
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        if !confirmed {
            return Err(ApiError::BadRequest(
                "confirm your account email before enabling briefings".into(),
            ));
        }
    }
    if ai_summary && input.ai_summary == Some(true) && !state.briefing_ai {
        return Err(ApiError::BadRequest(
            "AI summaries are not configured on this server".into(),
        ));
    }
    let next = enabled.then(|| {
        e.filter(|r| {
            r.2 && r.3 == timezone
                && r.4 == send_hour
                && (cadence == Cadence::Daily || r.5 == weekday)
        })
        .and_then(|r| r.7)
        .unwrap_or_else(|| b::next_run(Utc::now(), tz, cadence, send_hour as u32, day))
    });
    let row: SubscriptionRow = sqlx::query_as(
        "INSERT INTO briefing_subscriptions(user_id,cadence,enabled,timezone,send_hour,weekday,
           ai_summary,next_run_at,portfolio_id)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)
         ON CONFLICT (user_id,cadence,portfolio_id) DO UPDATE SET enabled=EXCLUDED.enabled,
           timezone=EXCLUDED.timezone,send_hour=EXCLUDED.send_hour,weekday=EXCLUDED.weekday,
           ai_summary=EXCLUDED.ai_summary,next_run_at=EXCLUDED.next_run_at,updated_at=now(),
           coverage_started_at=CASE WHEN EXCLUDED.enabled AND NOT briefing_subscriptions.enabled
             THEN now() ELSE briefing_subscriptions.coverage_started_at END
         RETURNING id,cadence,enabled,timezone,send_hour,weekday,ai_summary,next_run_at,last_sent_at",
    )
    .bind(user)
    .bind(cadence.as_str())
    .bind(enabled)
    .bind(&timezone)
    .bind(send_hour)
    .bind(weekday)
    .bind(ai_summary)
    .bind(next)
    .bind(portfolio)
    .fetch_one(&mut *tx)
    .await
    // The branding may be removed while this saves.
    .map_err(super::portfolio_routes::membership_error)?;
    if !enabled {
        cancel_outstanding(&mut tx, row.0, "Briefing turned off").await?;
    }
    tx.commit().await?;
    Ok(Json(subscription_json(cadence, Some(&row))))
}

async fn cancel_outstanding(
    tx: &mut Transaction<'_, Postgres>,
    subscription: Uuid,
    reason: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE briefing_deliveries SET status='cancelled',body='',body_html=NULL,logo=NULL,
           logo_type=NULL,locked_until=NULL,last_error=$2
         WHERE subscription_id=$1 AND status IN ('pending','delivering','failed')",
    )
    .bind(subscription)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    Path(cadence): Path<String>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let cadence = parse_cadence(&cadence)?;
    let saved: Option<(String, bool)> = sqlx::query_as(
        "SELECT timezone,ai_summary FROM briefing_subscriptions
         WHERE user_id=$1 AND cadence=$2 AND portfolio_id IS NULL",
    )
    .bind(caller.user_id)
    .bind(cadence.as_str())
    .fetch_optional(&state.pool)
    .await?;
    let (timezone, ai_summary) = saved.unwrap_or_else(|| ("UTC".into(), false));
    let briefing = scoped_briefing(
        &state.pool,
        caller.user_id,
        cadence,
        &timezone,
        Utc::now(),
        None,
        None,
    )
    .await?;
    let content = b::compose(
        &briefing,
        None,
        &state.public_url,
        &format!("{}/unsubscribe?token=preview", state.public_url),
    );
    Ok(Json(json!({
        "cadence": cadence.as_str(),
        "period": {"from": briefing.from, "to": briefing.to, "timezone": briefing.timezone},
        "subject": content.subject,
        "text": content.text,
        "aiSummary": ai_summary && state.briefing_ai,
        // Exactly what an AI summarizer would receive, for transparency.
        "aiInput": b::ai_input(&briefing),
    })))
}

async fn retry(
    State(state): State<AppState>,
    caller: Caller,
    Path(delivery): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    session_only(&caller)?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM briefing_deliveries WHERE id=$1 AND user_id=$2")
            .bind(delivery)
            .bind(caller.user_id)
            .fetch_optional(&state.pool)
            .await?;
    match status.as_deref() {
        None => return Err(ApiError::NotFound),
        Some("failed") => {}
        Some(_) => {
            return Err(ApiError::BadRequest(
                "only failed deliveries can be retried".into(),
            ))
        }
    }
    let (id, status): (Uuid, String) = sqlx::query_as(
        "UPDATE briefing_deliveries SET status='pending',attempts=0,last_error=NULL,
           next_attempt_at=now(),locked_until=NULL
         WHERE id=$1 AND user_id=$2 AND status='failed' RETURNING id,status",
    )
    .bind(delivery)
    .bind(caller.user_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(json!({"id": id, "status": status})))
}

#[derive(Deserialize)]
struct UnsubscribeQuery {
    token: String,
}

/// One-click unsubscribe (RFC 8058): no sign-in, the signed token names one subscription. Mail
/// clients POST `List-Unsubscribe=One-Click`; the body is ignored.
async fn unsubscribe(
    State(state): State<AppState>,
    Query(query): Query<UnsubscribeQuery>,
) -> Result<Json<Value>, ApiError> {
    let id = b::verify_unsubscribe_token(&state.identity_secret, query.token.trim())
        .ok_or(ApiError::NotFound)?;
    let mut tx = state.pool.begin().await?;
    let cadence: String = sqlx::query_scalar(
        "UPDATE briefing_subscriptions SET enabled=false,next_run_at=NULL,updated_at=now()
         WHERE id=$1 RETURNING cadence",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    cancel_outstanding(&mut tx, id, "Unsubscribed").await?;
    tx.commit().await?;
    Ok(Json(json!({"unsubscribed": true, "cadence": cadence})))
}

fn complete_period(
    now: DateTime<Utc>,
    tz: Tz,
    cadence: Cadence,
    zones: impl IntoIterator<Item = Tz>,
) -> (NaiveDate, NaiveDate) {
    zones
        .into_iter()
        .fold(b::period(now, tz, cadence), |range, zone| {
            range.min(b::period(now, zone, cadence))
        })
}

#[test]
fn excludes_unfinished_site_days() {
    let now = "2026-01-05T19:00:00Z".parse::<DateTime<Utc>>().unwrap();
    let zones = [chrono_tz::America::Los_Angeles, Tz::UTC];
    for cadence in [Cadence::Daily, Cadence::Weekly] {
        let (from, to) = complete_period(now, chrono_tz::Pacific::Auckland, cadence, zones);
        assert_eq!(to.to_string(), "2026-01-04");
        assert_eq!((to - from).num_days() + 1, cadence.days() as i64);
    }
}

/// `only` narrows the briefing to those sites; the user's memberships always apply as well.
pub(super) async fn scoped_briefing(
    pool: &PgPool,
    user: Uuid,
    cadence: Cadence,
    timezone: &str,
    now: DateTime<Utc>,
    coverage_start: Option<NaiveDate>,
    only: Option<&[Uuid]>,
) -> Result<Briefing, ApiError> {
    let tz = parse_tz(timezone).unwrap_or(Tz::UTC);
    let sites: Vec<(Uuid, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT s.id,s.name,s.timezone,
           GREATEST(s.created_at,s.tracking_history_start,
             now() - make_interval(days => s.retention_days))
         FROM sites s
         JOIN site_memberships m ON m.site_id=s.id AND m.user_id=$1
         WHERE ($2::uuid[] IS NULL OR s.id=ANY($2))
         ORDER BY lower(s.name),s.id",
    )
    .bind(user)
    .bind(only)
    .fetch_all(pool)
    .await?;
    let omitted_sites = sites.len().saturating_sub(MAX_SITES);
    let (from, to) = complete_period(
        now,
        tz,
        cadence,
        sites
            .iter()
            .take(MAX_SITES)
            .map(|s| parse_tz(&s.2).unwrap_or(Tz::UTC)),
    );
    let (from, to) = match coverage_start {
        Some(date) if cadence == Cadence::Daily && date < to => (date, date),
        // Across a cross-zone clock change, six or eight dates may have completed.
        // Don't expand the report to backfill a prolonged outage.
        Some(date) if cadence == Cadence::Weekly && (date - from).num_days().abs() <= 1 => {
            (date, to)
        }
        _ => (from, to),
    };
    let days = (to - from).num_days() + 1;
    let previous_to = from - ChronoDuration::days(1);
    let previous_from = previous_to - ChronoDuration::days(days - 1);
    let mut digests = Vec::new();
    for (site, name, site_tz, retained_since) in sites.into_iter().take(MAX_SITES) {
        // As in portfolio attention, never compare against a period that retention may have
        // removed. The dates are site-local because rollups and event bounds are site-local.
        let comparison_available = date_bounds(previous_from, previous_to, &site_tz)
            .map(|(start, _, _)| retained_since <= start)
            .unwrap_or(false);
        let mut d = SiteDigest {
            site_id: site,
            name,
            comparison_available,
            ..Default::default()
        };
        // Daily rollups are keyed by each site's local date; the period's dates are the
        // recipient's, so a site in another zone is reported for the same calendar days.
        let (pv, ppv, v, pvis, prior_best, history): (i64, i64, i64, i64, Option<i64>, i64) =
            sqlx::query_as(
                "SELECT COALESCE(sum(page_views) FILTER (WHERE metric_date BETWEEN $2 AND $3),0)::bigint,
                   COALESCE(sum(page_views) FILTER (WHERE metric_date BETWEEN $4 AND $5),0)::bigint,
                   COALESCE(sum(visitors) FILTER (WHERE metric_date BETWEEN $2 AND $3),0)::bigint,
                   COALESCE(sum(visitors) FILTER (WHERE metric_date BETWEEN $4 AND $5),0)::bigint,
                   max(page_views) FILTER (WHERE metric_date < $2),
                   count(*) FILTER (WHERE metric_date < $2)
                 FROM daily_site_rollups
                 WHERE site_id=$1 AND metric_date BETWEEN $2 - 365 AND $3",
            )
            .bind(site)
            .bind(from)
            .bind(to)
            .bind(previous_from)
            .bind(previous_to)
            .fetch_one(pool)
            .await?;
        (
            d.page_views,
            d.previous_page_views,
            d.visitors,
            d.previous_visitors,
        ) = (pv, ppv, v, pvis);
        // A record needs two weeks of history, so a new site's first days are not "records".
        if let (Some(prior_best), true) = (prior_best, history >= 14) {
            let best: Option<(NaiveDate, i64)> = sqlx::query_as(
                "SELECT metric_date,page_views FROM daily_site_rollups
                 WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3
                 ORDER BY page_views DESC,metric_date LIMIT 1",
            )
            .bind(site)
            .bind(from)
            .bind(to)
            .fetch_optional(pool)
            .await?;
            if let Some((date, views)) = best.filter(|b| prior_best > 0 && b.1 > prior_best) {
                d.record = Some(Record {
                    date,
                    page_views: views,
                    previous_best: prior_best,
                });
            }
        }
        // Tracking health: the same cadence assessment as the site's health panel.
        let health = collection_health(pool, site).await?;
        if let Some(cadence) = &health.cadence {
            let input = crate::attention::OutageInput {
                state: cadence["state"].as_str().unwrap_or_default(),
                silent_minutes: cadence["silentMinutes"].as_i64(),
                expected_events: cadence["expectedEvents"].as_f64(),
                summary: cadence["summary"].as_str().unwrap_or_default(),
                remedy: cadence["remedies"][0].as_str(),
            };
            d.tracking_issue = crate::attention::outage_finding(&input, days).map(|f| f.title);
        }
        // Recommendations are current even when analytics cover a catch-up period.
        let site_today = now
            .with_timezone(&parse_tz(&site_tz).unwrap_or(Tz::UTC))
            .date_naive();
        let seo: Vec<(String, String, f64)> = sqlx::query_as(
            "SELECT subject,recommended_action,potential_clicks FROM seo_tasks
             WHERE site_id=$1 AND (status='open' OR (status='snoozed' AND snoozed_until<=$2))
             ORDER BY potential_clicks DESC,id LIMIT 3",
        )
        .bind(site)
        .bind(site_today)
        .fetch_all(pool)
        .await?;
        d.seo = seo
            .into_iter()
            .map(|(subject, action, potential_clicks)| SeoItem {
                subject,
                action,
                potential_clicks,
            })
            .collect();
        // AI assistant referrals use the dashboard's channel rules over raw page views.
        if let (Ok((split, end, _)), Ok((start, _, _))) = (
            date_bounds(from, to, &site_tz),
            date_bounds(previous_from, previous_to, &site_tz),
        ) {
            // UTC-day IDs can span two site-local dates. Include all human events,
            // not just the page views used for attribution below.
            if cadence == Cadence::Weekly {
                (d.visitors, d.previous_visitors) = sqlx::query_as(
                    "SELECT count(DISTINCT visitor_id) FILTER (WHERE occurred_at >= $3),
                            count(DISTINCT visitor_id) FILTER (WHERE occurred_at < $3)
                     FROM events WHERE site_id=$1 AND traffic_class='human'
                     AND occurred_at >= $2 AND occurred_at < $4",
                )
                .bind(site)
                .bind(start)
                .bind(split)
                .bind(end)
                .fetch_one(pool)
                .await?;
            }
            let hosts = internal_referrer_hosts(pool, site).await?;
            let events = super::portfolio_routes::attention_events();
            let (ai, ai_previous): (i64, i64) = sqlx::query_as(&format!(
                "{events} SELECT count(DISTINCT visitor_id) FILTER (WHERE cur AND channel='AI Assistants'), \
                   count(DISTINCT visitor_id) FILTER (WHERE NOT cur AND channel='AI Assistants') FROM e"
            ))
            .bind(site)
            .bind(start)
            .bind(split)
            .bind(&hosts)
            .bind(end)
            .fetch_one(pool)
            .await?;
            (d.ai_visitors, d.previous_ai_visitors) = (ai, ai_previous);
        }
        digests.push(d);
    }
    Ok(Briefing {
        cadence,
        timezone: tz.name().to_owned(),
        from,
        to,
        sites: digests,
        omitted_sites,
    })
}

type ClaimedSubscription = (
    Uuid,
    Uuid,
    String,
    String,
    i16,
    i16,
    bool,
    DateTime<Utc>,
    Option<Uuid>,
);

/// Queues one email per due subscription and period. Each subscription is claimed with a short
/// lease before rendering, and the (subscription, period) key is unique, so overlapping workers,
/// restarts and the repeated DST hour never queue a period twice. Returns emails queued.
pub async fn enqueue_briefings(
    state: &AppState,
    summarizer: &impl Summarizer,
    now: DateTime<Utc>,
) -> Result<u64, ApiError> {
    let pool = &state.pool;
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM briefing_subscriptions WHERE enabled AND next_run_at<=$1
         ORDER BY next_run_at,id LIMIT 50",
    )
    .bind(now)
    .fetch_all(pool)
    .await?;
    let mut queued = 0;
    let started = Instant::now();
    'due: for id in due {
        if started.elapsed().as_secs() >= 40 {
            break;
        }
        let claimed: Option<ClaimedSubscription> = sqlx::query_as(
            "UPDATE briefing_subscriptions SET next_run_at=GREATEST(now(),$2::timestamptz)+interval '15 minutes'
             WHERE id=$1 AND enabled AND next_run_at<=$2
             RETURNING id,user_id,cadence,timezone,send_hour,weekday,ai_summary,updated_at,
               portfolio_id",
        )
        .bind(id)
        .bind(now)
        .fetch_optional(pool)
        .await?;
        let Some((id, user, cadence, timezone, hour, weekday, ai_summary, version, portfolio)) =
            claimed
        else {
            continue;
        };
        // A client report covers only its portfolio's current sites, in that client's branding.
        let (brand, portfolio_sites) = match portfolio {
            Some(group) => match fetch_brand(pool, user, group).await? {
                Some(brand) => (
                    Some(brand),
                    Some(portfolio_site_ids(pool, user, group).await?),
                ),
                None => continue,
            },
            None => (None, None),
        };
        let site_filter = portfolio_sites.as_deref();
        let Some(cadence) = Cadence::parse(&cadence) else {
            continue;
        };
        let tz = parse_tz(&timezone).unwrap_or(Tz::UTC);
        let coverage_start = if cadence == Cadence::Weekly {
            let last: Option<String> = sqlx::query_scalar(
                "SELECT d.period_key FROM briefing_deliveries d
                 JOIN briefing_subscriptions s ON s.id=d.subscription_id
                 WHERE s.id=$1 AND s.updated_at=$2 AND d.created_at >= s.coverage_started_at
                 ORDER BY d.period_key DESC LIMIT 1",
            )
            .bind(id)
            .bind(version)
            .fetch_optional(pool)
            .await?;
            last.as_deref()
                .and_then(|key| key.strip_prefix("weekly:"))
                .and_then(|date| date.parse::<NaiveDate>().ok())
                .and_then(|date| date.succ_opt())
        } else {
            None
        };
        let briefing = match scoped_briefing(
            pool,
            user,
            cadence,
            &timezone,
            now,
            coverage_start,
            site_filter,
        )
        .await
        {
            Ok(briefing) => briefing,
            Err(error) => {
                tracing::error!(%error, "briefing could not be built");
                continue;
            }
        };
        // A cross-zone DST jump can complete two dates between consecutive runs.
        // Only bridge a one-day gap in this opt-in; never backfill a new subscription.
        let mut reports = Vec::with_capacity(2);
        if cadence == Cadence::Daily {
            let missing = briefing.to - ChronoDuration::days(1);
            let bridge: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM briefing_deliveries WHERE subscription_id=$1
                 AND period_key=$2 AND created_at >= (
                   SELECT coverage_started_at FROM briefing_subscriptions WHERE id=$1 AND updated_at=$3
                 )) AND NOT EXISTS(
                 SELECT FROM briefing_deliveries WHERE subscription_id=$1 AND period_key=$4)",
            )
            .bind(id)
            .bind(b::period_key(cadence, missing - ChronoDuration::days(1)))
            .bind(version)
            .bind(b::period_key(cadence, missing))
            .fetch_one(pool)
            .await?;
            if bridge {
                reports.push(
                    scoped_briefing(
                        pool,
                        user,
                        cadence,
                        &timezone,
                        now,
                        Some(missing),
                        site_filter,
                    )
                    .await?,
                );
            }
        }
        reports.push(briefing);
        for briefing in reports {
            let key = b::period_key(cadence, briefing.to);
            let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM briefing_deliveries WHERE subscription_id=$1 AND period_key=$2)",
        )
        .bind(id)
        .bind(&key)
        .fetch_one(pool)
        .await?;
            if !exists && !briefing.sites.is_empty() {
                let sites: Vec<_> = briefing.sites.iter().map(|s| s.site_id).collect();
                let authorized: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM briefing_subscriptions s JOIN users u ON u.id=s.user_id WHERE s.id=$1 AND s.enabled AND s.updated_at=$2 AND u.disabled_at IS NULL AND $3::uuid[] <@ ARRAY(SELECT site_id FROM site_memberships WHERE user_id=s.user_id) AND (s.portfolio_id IS NULL OR $3::uuid[] <@ ARRAY(SELECT site_id FROM portfolio_sites WHERE portfolio_id=s.portfolio_id)))").bind(id).bind(version).bind(&sites).fetch_one(pool).await?;
                if !authorized {
                    continue 'due;
                }
                let summary = if ai_summary && state.briefing_ai && brand.is_none() {
                    // Aggregates only; on any failure the email stays deterministic.
                    match summarizer.summarize(&b::ai_input(&briefing)).await {
                        Ok(text) => Some(text),
                        Err(error) => {
                            tracing::warn!(%error, "briefing AI summary unavailable");
                            None
                        }
                    }
                } else {
                    None
                };
                let token = b::unsubscribe_token(&state.identity_secret, id);
                let unsubscribe = format!("{}/unsubscribe?token={token}", state.public_url);
                let (subject, text, html) = match &brand {
                    Some(brand) => {
                        let mail = compose_client(&briefing, &brand.email(), &unsubscribe);
                        (mail.subject, mail.text, Some(mail.html))
                    }
                    None => {
                        let mail = b::compose(
                            &briefing,
                            summary.as_deref(),
                            &state.public_url,
                            &unsubscribe,
                        );
                        (mail.subject, mail.text, None)
                    }
                };
                let inserted = sqlx::query(
                        "INSERT INTO briefing_deliveries(subscription_id,user_id,period_key,subject,
                           body,ai_summary,site_ids,brand_name,body_html,logo_type,logo,brand_revision)
                         SELECT $1,$2,$3,$4,$5,$6,$7,$9,$10,$11,$12,$13 FROM briefing_subscriptions
                         WHERE id=$1 AND enabled AND updated_at=$8 ON CONFLICT (subscription_id,period_key) DO NOTHING",
                    )
                    .bind(id)
                    .bind(user)
                    .bind(&key)
                    .bind(&subject)
                    .bind(&text)
                    .bind(summary.is_some()).bind(&sites).bind(version)
                    // Snapshot the branding so retries resend exactly the same email.
                    .bind(brand.as_ref().map(|b| &b.display_name))
                    .bind(&html)
                    .bind(brand.as_ref().and_then(|b| b.logo_type.as_ref()))
                    .bind(brand.as_ref().and_then(|b| b.logo.as_ref()))
                    .bind(brand.as_ref().map(|b| b.revision))
                    .execute(pool)
                    .await?;
                queued += inserted.rows_affected();
            }
        }
        let day = b::weekday_from_iso(weekday).unwrap_or(Weekday::Mon);
        sqlx::query(
            "UPDATE briefing_subscriptions SET next_run_at=$2 WHERE id=$1 AND enabled AND updated_at=$3",
        )
        .bind(id)
        .bind(b::next_run(now, tz, cadence, hour as u32, day)).bind(version)
        .execute(pool)
        .await?;
    }
    Ok(queued)
}

#[derive(sqlx::FromRow)]
struct DeliveryClaim {
    id: Uuid,
    subscription_id: Uuid,
    subject: String,
    body: String,
    attempts: i32,
    brand_name: Option<String>,
    body_html: Option<String>,
    logo_type: Option<String>,
    logo: Option<Vec<u8>>,
}

/// Sends queued emails with the same lease, backoff and give-up rules as alert notifications.
pub async fn deliver_briefings(
    state: &AppState,
    mailer: &impl Mailer,
    now: DateTime<Utc>,
) -> Result<DeliverySummary, ApiError> {
    let pool = &state.pool;
    let mut summary = DeliverySummary::default();
    let started = Instant::now();
    for _ in 0..200 {
        if started.elapsed().as_secs() >= 40 {
            break;
        }
        let now = now + ChronoDuration::milliseconds(started.elapsed().as_millis() as i64);
        let lease = now + ChronoDuration::minutes(2);
        let claimed: Option<DeliveryClaim> = sqlx::query_as(
            "UPDATE briefing_deliveries SET status='delivering',locked_until=$2
             WHERE id=(
               SELECT id FROM briefing_deliveries
               WHERE (status='pending' AND next_attempt_at<=$1)
                  OR (status='delivering' AND locked_until<=$1)
               ORDER BY next_attempt_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING id,subscription_id,subject,body,attempts,brand_name,body_html,logo_type,logo",
        )
        .bind(now)
        .bind(lease)
        .fetch_optional(pool)
        .await?;
        let Some(claim) = claimed else {
            break;
        };
        let (id, subscription, attempts) = (claim.id, claim.subscription_id, claim.attempts);
        let target: Option<(bool, String, bool)> = sqlx::query_as(
            "SELECT s.enabled,u.email,u.disabled_at IS NULL FROM briefing_subscriptions s
             JOIN users u ON u.id=s.user_id JOIN briefing_deliveries d ON d.subscription_id=s.id
             WHERE s.id=$1 AND d.id=$2 AND d.locked_until=$3 AND d.status='delivering'
             AND d.site_ids <@ ARRAY(SELECT site_id FROM site_memberships WHERE user_id=s.user_id)
             AND (s.portfolio_id IS NULL OR EXISTS (SELECT FROM portfolio_brands b
               WHERE b.portfolio_id=s.portfolio_id AND b.revision=d.brand_revision))
             AND (s.portfolio_id IS NULL OR d.site_ids <@ ARRAY(
               SELECT site_id FROM portfolio_sites WHERE portfolio_id=s.portfolio_id))
             AND EXISTS(SELECT FROM briefing_email_verifications v WHERE v.user_id=s.user_id
               AND v.email=u.email AND v.verified_at IS NOT NULL)",
        )
        .bind(subscription)
        .bind(id)
        .bind(lease)
        .fetch_optional(pool)
        .await?;
        let outcome = match target {
            None => Err((
                "cancelled",
                "subscription or site access changed".to_owned(),
            )),
            Some((false, _, _)) => Err(("cancelled", "the briefing was turned off".to_owned())),
            Some((_, _, false)) => Err(("cancelled", "the account is disabled".to_owned())),
            Some((true, email, true)) => {
                let token = b::unsubscribe_token(&state.identity_secret, subscription);
                let outgoing = OutgoingEmail {
                    to: email,
                    subject: claim.subject,
                    text: claim.body,
                    unsubscribe_url: format!(
                        "{}/api/briefings/unsubscribe?token={token}",
                        state.public_url
                    ),
                    message_id: match claim.brand_name {
                        Some(_) => format!("{id}@reports"),
                        None => format!("{id}@slimlytics"),
                    },
                    from_name: claim.brand_name,
                    html: claim.body_html,
                    logo: claim
                        .logo_type
                        .zip(claim.logo)
                        .map(|(content_type, body)| InlineImage { content_type, body }),
                };
                mailer.send(&outgoing).await.map_err(|e| ("retry", e))
            }
        };
        let attempts = attempts + 1;
        match outcome {
            Ok(()) => {
                summary.delivered += 1;
                sqlx::query(
                    "UPDATE briefing_deliveries SET status='delivered',body='',body_html=NULL,logo=NULL,
                       logo_type=NULL,attempts=$2,delivered_at=$3,
                       locked_until=NULL,last_error=NULL WHERE id=$1 AND locked_until=$4",
                )
                .bind(id)
                .bind(attempts)
                .bind(now)
                .bind(lease)
                .execute(pool)
                .await?;
                sqlx::query("UPDATE briefing_subscriptions SET last_sent_at=$2 WHERE id=$1")
                    .bind(subscription)
                    .bind(now)
                    .execute(pool)
                    .await?;
            }
            Err((kind, error)) => {
                let error: String = error.chars().take(500).collect();
                let (status, attempts) = if kind == "cancelled" {
                    summary.cancelled += 1;
                    ("cancelled", attempts - 1)
                } else if attempts >= MAX_ATTEMPTS {
                    summary.failed += 1;
                    ("failed", attempts)
                } else {
                    summary.retried += 1;
                    ("pending", attempts)
                };
                sqlx::query(
                    "UPDATE briefing_deliveries SET status=$2,attempts=$3,last_error=$4,
                       body=CASE WHEN $2='cancelled' THEN '' ELSE body END,
                       body_html=CASE WHEN $2='cancelled' THEN NULL ELSE body_html END,
                       logo_type=CASE WHEN $2='cancelled' THEN NULL ELSE logo_type END,
                       logo=CASE WHEN $2='cancelled' THEN NULL ELSE logo END,
                       next_attempt_at=$5,locked_until=NULL WHERE id=$1 AND locked_until=$6",
                )
                .bind(id)
                .bind(status)
                .bind(attempts)
                .bind(error)
                .bind(now + retry_delay(attempts))
                .bind(lease)
                .execute(pool)
                .await?;
            }
        }
    }
    Ok(summary)
}
