use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// Rebuild completed local calendar days. The current day remains raw so dashboards include
/// newly collected events immediately without maintaining approximate distinct counters.
pub async fn refresh_daily_rollups(pool: &PgPool, days: i64) -> Result<u64, sqlx::Error> {
    Ok(refresh_daily_rollups_with_cutoff(pool, days).await?.0)
}

/// Return the PostgreSQL clock used for site-local date boundaries only after commit.
pub async fn refresh_daily_rollups_with_cutoff(
    pool: &PgPool,
    days: i64,
) -> Result<(u64, DateTime<Utc>), sqlx::Error> {
    let days = days.clamp(2, 3660) as i32;
    let mut tx = pool.begin().await?;
    let cutoff = sqlx::query_scalar("SELECT now()")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM daily_site_rollups r USING sites s
         WHERE r.site_id=s.id
           AND r.metric_date < (now() AT TIME ZONE s.timezone)::date - s.retention_days",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM daily_site_rollups r USING sites s
         WHERE r.site_id=s.id
           AND r.metric_date >= (now() AT TIME ZONE s.timezone)::date - $1",
    )
    .bind(days)
    .execute(&mut *tx)
    .await?;
    let inserted = sqlx::query(
        "INSERT INTO daily_site_rollups(
           site_id,metric_date,page_views,visitors,sessions,custom_events,bot_requests,
           ai_crawler_requests,revenue,refreshed_at
         )
         SELECT s.id,(e.occurred_at AT TIME ZONE s.timezone)::date,
           count(*) FILTER(WHERE e.traffic_class='human' AND e.event_name='pageview'),
           count(DISTINCT e.visitor_id) FILTER(WHERE e.traffic_class='human'),
           count(DISTINCT e.session_id) FILTER(WHERE e.traffic_class='human'),
           count(*) FILTER(WHERE e.traffic_class='human' AND e.event_name<>'pageview'),
           count(*) FILTER(WHERE e.traffic_class='bot'),
           count(*) FILTER(WHERE e.automation_category='ai-crawler'),
           COALESCE(sum(e.revenue_amount) FILTER(WHERE e.traffic_class='human'),0),now()
         FROM sites s JOIN events e ON e.site_id=s.id
         WHERE e.occurred_at >= now() - make_interval(days => $1 + 2)
           AND e.occurred_at < now() + interval '1 day'
           AND (e.occurred_at AT TIME ZONE s.timezone)::date >=
                 (now() AT TIME ZONE s.timezone)::date - $1
           AND (e.occurred_at AT TIME ZONE s.timezone)::date <
                 (now() AT TIME ZONE s.timezone)::date
         GROUP BY s.id,(e.occurred_at AT TIME ZONE s.timezone)::date",
    )
    .bind(days)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok((inserted, cutoff))
}

/// A visitor-day (visitor ids rotate at UTC midnight) is automated when it loads at least
/// this many pages...
pub const RAPID_MIN_PAGEVIEWS: i64 = 5;
/// ...of which at least this many, and this share, are distinct paths (crawling, as opposed to a
/// single-page app rewriting its own URL or a person replaying a page)...
pub const RAPID_MIN_DISTINCT_PATHS: i64 = 5;
pub const RAPID_MIN_DISTINCT_PATH_SHARE: f64 = 0.6;
/// ...with a median gap between consecutive page views under this many seconds...
pub const RAPID_MAX_MEDIAN_GAP_SECONDS: f64 = 2.0;
// ...and it sent no custom events and arrived from no other site.

/// Reclassify browser visitor-days that browse like a crawler as `bot` with reason `rapid`,
/// covering the last `days` UTC days (today included), one day per statement. The rule needs
/// several events, so it runs after collection rather than at ingest. Each run re-evaluates
/// human and `rapid` events together, so it is idempotent, and a visitor-day that stops
/// matching (for example, a custom event arrives later) returns to human. Goal completions
/// are kept: every conversion report counts only completions whose event is human.
/// Refresh daily rollups afterwards for the days covered.
pub async fn classify_rapid_visitors(pool: &PgPool, days: i64) -> Result<u64, sqlx::Error> {
    let days = days.clamp(1, 3660);
    // Skip empty days before the oldest retained event (events_retention_idx).
    let oldest: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT min(occurred_at) FROM events")
        .fetch_one(pool)
        .await?;
    let Some(oldest) = oldest else {
        return Ok(0);
    };
    let today = Utc::now().date_naive();
    let days = days
        .min((today - oldest.date_naive()).num_days() + 1)
        .max(1);
    let mut changed = 0;
    for offset in 0..days {
        let day = today - chrono::Days::new(offset as u64);
        let start = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
        let end = start + chrono::Duration::days(1);
        changed += sqlx::query(
            "WITH day_events AS (
               SELECT e.site_id,e.visitor_id,e.occurred_at,e.event_name,e.path,
                 lower(e.referrer_host) referrer_host,lower(s.domain) domain
               FROM events e JOIN sites s ON s.id=e.site_id
               WHERE e.occurred_at >= $1 AND e.occurred_at < $2
                 AND e.ingestion_source='browser'
                 AND (e.traffic_class='human' OR e.bot_reason='rapid')
             ), gaps AS (
               SELECT *, extract(epoch FROM occurred_at - lag(occurred_at)
                 OVER (PARTITION BY site_id,visitor_id ORDER BY occurred_at)) gap
               FROM day_events
             ), verdict AS (
               SELECT site_id,visitor_id,COALESCE(
                 count(*) FILTER (WHERE event_name='pageview') >= $3
                 AND count(*) FILTER (WHERE event_name<>'pageview') = 0
                 AND count(DISTINCT path) >= $4
                 AND count(DISTINCT path) >= $5 * count(*)
                 AND percentile_cont(0.5) WITHIN GROUP (ORDER BY gap) < $6
                 AND NOT bool_or(referrer_host IS NOT NULL
                   AND referrer_host <> domain AND referrer_host <> 'www.' || domain
                   AND 'www.' || referrer_host <> domain),
               false) rapid
               FROM gaps GROUP BY site_id,visitor_id
             )
             UPDATE events e SET
               traffic_class=CASE WHEN v.rapid THEN 'bot' ELSE 'human' END::traffic_class,
               bot_reason=CASE WHEN v.rapid THEN 'rapid' END
             FROM verdict v
             WHERE e.site_id=v.site_id AND e.visitor_id=v.visitor_id
               AND e.occurred_at >= $1 AND e.occurred_at < $2
               AND e.ingestion_source='browser'
               AND ((v.rapid AND e.traffic_class='human')
                 OR (NOT v.rapid AND e.bot_reason='rapid'))",
        )
        .bind(start)
        .bind(end)
        .bind(RAPID_MIN_PAGEVIEWS)
        .bind(RAPID_MIN_DISTINCT_PATHS)
        .bind(RAPID_MIN_DISTINCT_PATH_SHARE)
        .bind(RAPID_MAX_MEDIAN_GAP_SECONDS)
        .execute(pool)
        .await?
        .rows_affected();
    }
    Ok(changed)
}

/// Delete at most `batch_size` raw events, and at most `batch_size` server-reported
/// conversions, that have exceeded their site's retention period. Related stream and
/// goal-completion rows are removed by foreign-key cascades.
pub async fn prune_expired_events(pool: &PgPool, batch_size: i64) -> Result<u64, sqlx::Error> {
    let limit = batch_size.clamp(1, 10_000);
    let result = sqlx::query(
        "WITH expired AS (\
             SELECT e.id \
             FROM events e \
             JOIN sites s ON s.id = e.site_id \
             WHERE e.occurred_at < now() - make_interval(days => s.retention_days) \
             ORDER BY e.occurred_at \
             LIMIT $1 \
             FOR UPDATE OF e SKIP LOCKED\
         ) \
         DELETE FROM events e \
         USING expired \
         WHERE e.id = expired.id",
    )
    .bind(limit)
    .execute(pool)
    .await?;
    // Server-reported conversions follow the same retention; refunds of an expired sale
    // cascade with it.
    let conversions = sqlx::query(
        "DELETE FROM revenue_conversions c WHERE c.id IN (
           SELECT c2.id FROM revenue_conversions c2 JOIN sites s ON s.id=c2.site_id
           WHERE c2.occurred_at < now() - make_interval(days => s.retention_days)
           LIMIT $1)",
    )
    .bind(limit)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() + conversions.rows_affected())
}

/// Remove OAuth state that can no longer be used: expired authorization codes, refresh
/// tokens of ended connections, and client registrations that never completed an
/// authorization. Rotated-out refresh tokens of a live connection are kept for its whole
/// lifetime: replaying any of them must still revoke the connection.
pub async fn prune_oauth_state(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let codes = sqlx::query("DELETE FROM oauth_codes WHERE expires_at<now()")
        .execute(pool)
        .await?
        .rows_affected();
    // Lock ended connections before touching their refresh rows (the same parent-first
    // order exchange_refresh uses). SKIP LOCKED leaves any connection a refresh is renewing
    // right now for the next run, so a just-extended connection never loses its history.
    let refresh = sqlx::query(
        "WITH ended AS (
           SELECT t.id FROM api_tokens t
           WHERE (t.revoked_at IS NOT NULL OR t.expires_at<now())
             AND EXISTS (SELECT 1 FROM oauth_refresh_tokens r WHERE r.api_token_id=t.id)
           FOR UPDATE SKIP LOCKED
         )
         DELETE FROM oauth_refresh_tokens r USING ended WHERE r.api_token_id=ended.id",
    )
    .execute(pool)
    .await?
    .rows_affected();
    let clients = sqlx::query(
        "DELETE FROM oauth_clients c
         WHERE c.last_used_at IS NULL AND c.created_at<now()-interval '1 day'
           AND NOT EXISTS (SELECT 1 FROM oauth_codes o WHERE o.client_id=c.id)",
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(codes + refresh + clients)
}

/// Remove expired WebAuthn challenges and sign-in sessions that ended over 30 days ago.
pub async fn prune_auth_state(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let challenges = sqlx::query("DELETE FROM webauthn_challenges WHERE expires_at<now()")
        .execute(pool)
        .await?
        .rows_affected();
    let sessions = sqlx::query(
        "DELETE FROM user_sessions
         WHERE coalesce(revoked_at, expires_at) < now()-interval '30 days'",
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(challenges + sessions)
}

/// Delete heatmap counters older than `heatmaps::RETENTION_DAYS`, or than the site's own
/// retention when that is shorter.
pub async fn prune_heatmaps(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM heatmap_bins h USING sites s
         WHERE h.site_id=s.id
           AND h.day <= (now() AT TIME ZONE s.timezone)::date - LEAST(s.retention_days,$1)",
    )
    .bind(crate::heatmaps::RETENTION_DAYS)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Remove old SSE replay rows; live streams only replay recent events on reconnect.
pub async fn prune_stream_events(pool: &PgPool, max_age_hours: i32) -> Result<u64, sqlx::Error> {
    let hours = max_age_hours.clamp(1, 168);
    let result = sqlx::query(
        "DELETE FROM stream_events WHERE created_at < now() - make_interval(hours => $1)",
    )
    .bind(hours)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}
