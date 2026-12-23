//! Per-user organization of the All sites view: pinned sites and named portfolios (groups).
//! Everything is scoped to the caller; other users' pins and groups are never visible, and a
//! site can only be pinned or grouped while the caller is a member of it. Membership removal
//! cascades in the database, so a lost site silently drops out of pins and groups.
use super::*;

const MAX_NAME: usize = 80;
const MAX_GROUPS: i64 = 100;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/portfolio", get(get_portfolio))
        .route("/api/portfolio/attention", get(get_attention))
        .route("/api/portfolios", post(create_group))
        .route(
            "/api/portfolios/{group_id}",
            axum::routing::patch(update_group).delete(delete_group),
        )
        .route(
            "/api/sites/{site_id}/favorite",
            axum::routing::put(pin).delete(unpin),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GroupInput {
    name: Option<String>,
    site_ids: Option<Vec<Uuid>>,
}

async fn get_portfolio(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    let favorites: Vec<Uuid> = sqlx::query_scalar(
        "SELECT site_id FROM site_favorites WHERE user_id=$1 ORDER BY created_at, site_id",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    let groups: Vec<(Uuid, String, Vec<Uuid>, Option<Value>)> = sqlx::query_as(&format!(
        "SELECT p.id, p.name,
                COALESCE(array_agg(ps.site_id ORDER BY ps.site_id) FILTER (WHERE ps.site_id IS NOT NULL), '{{}}'),
                {BRAND_SUMMARY}
         FROM portfolios p LEFT JOIN portfolio_sites ps ON ps.portfolio_id=p.id
         WHERE p.user_id=$1
         GROUP BY p.id ORDER BY lower(p.name), p.id"
    ))
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "favorites": favorites,
        "groups": groups
            .into_iter()
            .map(|(id, name, sites, brand)| group_json(id, &name, &sites, brand))
            .collect::<Vec<_>>(),
    })))
}

/// White-label branding (#161) in brief: whether a group has it, and what clients may see.
const BRAND_SUMMARY: &str = "(SELECT jsonb_build_object('displayName', b.display_name, \
     'template', b.template) FROM portfolio_brands b WHERE b.portfolio_id=p.id)";

fn group_json(id: Uuid, name: &str, site_ids: &[Uuid], brand: Option<Value>) -> Value {
    json!({"id": id, "name": name, "siteIds": site_ids, "brand": brand})
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!(
            "portfolio name must be 1-{MAX_NAME} characters"
        )));
    }
    Ok(name.to_owned())
}

/// Deduplicates and confirms the caller is a member of every site; any unknown or foreign site
/// is reported as not found so a request never reveals which sites exist.
async fn member_sites(pool: &PgPool, user: Uuid, ids: &[Uuid]) -> Result<Vec<Uuid>, ApiError> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids.dedup();
    if ids.len() > 1000 {
        return Err(ApiError::BadRequest("too many sites".into()));
    }
    let found: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM site_memberships WHERE user_id=$1 AND site_id=ANY($2)",
    )
    .bind(user)
    .bind(&ids)
    .fetch_one(pool)
    .await?;
    if found != ids.len() as i64 {
        return Err(ApiError::NotFound);
    }
    Ok(ids)
}

async fn replace_sites(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    group: Uuid,
    user: Uuid,
    sites: &[Uuid],
) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM portfolio_sites WHERE portfolio_id=$1")
        .bind(group)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "INSERT INTO portfolio_sites(portfolio_id,user_id,site_id) SELECT $1,$2,unnest($3::uuid[])",
    )
    .bind(group)
    .bind(user)
    .bind(sites)
    .execute(&mut **tx)
    .await
    .map_err(membership_error)?;
    Ok(())
}

async fn create_group(
    State(state): State<AppState>,
    caller: Caller,
    Json(input): Json<GroupInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let user = caller.user_id;
    let name = clean_name(input.name.as_deref().unwrap_or_default())?;
    let sites = member_sites(&state.pool, user, &input.site_ids.unwrap_or_default()).await?;
    let mut tx = state.pool.begin().await?;
    // Serialize quota checks for concurrent creates by this user only.
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM portfolios WHERE user_id=$1")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_GROUPS {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_GROUPS} portfolios per user"
        )));
    }
    let id: Uuid =
        sqlx::query_scalar("INSERT INTO portfolios(user_id,name) VALUES($1,$2) RETURNING id")
            .bind(user)
            .bind(&name)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_conflict)?;
    replace_sites(&mut tx, id, user, &sites).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(group_json(id, &name, &sites, None)),
    ))
}

async fn update_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
    Json(input): Json<GroupInput>,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    let new_name = input.name.as_deref().map(clean_name).transpose()?;
    let new_sites = match &input.site_ids {
        Some(ids) => Some(member_sites(&state.pool, user, ids).await?),
        None => None,
    };
    let mut tx = state.pool.begin().await?;
    let (name, brand): (String, Option<Value>) = sqlx::query_as(&format!(
        "UPDATE portfolios p SET name=COALESCE($3,p.name) WHERE p.id=$1 AND p.user_id=$2
         RETURNING p.name, {BRAND_SUMMARY}"
    ))
    .bind(group)
    .bind(user)
    .bind(new_name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_conflict)?
    .ok_or(ApiError::NotFound)?;
    if let Some(sites) = &new_sites {
        replace_sites(&mut tx, group, user, sites).await?;
    }
    let sites: Vec<Uuid> = sqlx::query_scalar(
        "SELECT site_id FROM portfolio_sites WHERE portfolio_id=$1 ORDER BY site_id",
    )
    .bind(group)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(group_json(group, &name, &sites, brand)))
}

async fn delete_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let deleted = sqlx::query("DELETE FROM portfolios WHERE id=$1 AND user_id=$2")
        .bind(group)
        .bind(caller.user_id)
        .execute(&state.pool)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

// Membership may disappear between validation and the foreign key check.
pub(super) fn membership_error(error: sqlx::Error) -> ApiError {
    if error
        .as_database_error()
        .is_some_and(|db| db.is_foreign_key_violation())
    {
        ApiError::NotFound
    } else {
        ApiError::Database(error)
    }
}

/// Pinning only needs read access: viewers organize their own dashboard too.
async fn pin(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_site(&state.pool, caller.user_id, site, false).await?;
    sqlx::query("INSERT INTO site_favorites(user_id,site_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(caller.user_id)
        .bind(site)
        .execute(&state.pool)
        .await
        .map_err(membership_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unpin(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    // Idempotent and membership-free: unpinning a site you no longer see is harmless.
    sqlx::query("DELETE FROM site_favorites WHERE user_id=$1 AND site_id=$2")
        .bind(caller.user_id)
        .bind(site)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sites examined per request; larger portfolios report the rest as partial.
const MAX_ATTENTION_SITES: usize = 200;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AttentionQuery {
    days: Option<i64>,
    sort: Option<String>,
}

type AttentionSite = (Uuid, String, String, DateTime<Utc>);
type SiteFinding = (Uuid, String, crate::attention::Draft, NaiveDate, NaiveDate);

/// What needs attention across every site the caller can see, ranked. Each site's checks run
/// independently: a site whose data cannot be read, or whose history does not yet cover the
/// comparison period, is listed under `partial` rather than failing the whole response.
async fn get_attention(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Query(q): Query<AttentionQuery>,
) -> Result<Json<Value>, ApiError> {
    use crate::attention::Sort;
    let days = q.days.unwrap_or(7);
    if ![7, 14, 28].contains(&days) {
        return Err(ApiError::BadRequest("days must be 7, 14 or 28".into()));
    }
    let sort = Sort::parse(q.sort.as_deref())
        .ok_or_else(|| ApiError::BadRequest("sort must be priority or opportunity".into()))?;
    Ok(Json(
        attention_report(&state.pool, user, days, sort, None).await?,
    ))
}

/// The attention report for the caller's sites, optionally narrowed to `only` (which the caller
/// has already checked are member sites). Shared by the dashboard panel and portfolio
/// intelligence, so both apply identical checks, thresholds and membership rules.
pub(super) async fn attention_report(
    pool: &PgPool,
    user: Uuid,
    days: i64,
    sort: crate::attention::Sort,
    only: Option<&[Uuid]>,
) -> Result<Value, ApiError> {
    use crate::attention::{rank, Sort};
    let now = Utc::now();
    // Whether retained history reaches back to the start of the comparison period.
    let sites: Vec<AttentionSite> = sqlx::query_as(
        "SELECT s.id, s.name, s.timezone, \
           GREATEST(s.created_at, s.tracking_history_start, \
             now() - make_interval(days => s.retention_days)) \
         FROM sites s JOIN site_memberships m ON m.site_id=s.id \
         WHERE m.user_id=$1 AND ($2::uuid[] IS NULL OR s.id=ANY($2)) \
         ORDER BY lower(s.name), s.id",
    )
    .bind(user)
    .bind(only)
    .fetch_all(pool)
    .await?;
    let mut findings: Vec<SiteFinding> = vec![];
    let mut partial = vec![];
    for (index, (id, name, zone, retained)) in sites.iter().enumerate() {
        if index >= MAX_ATTENTION_SITES {
            partial.push(json!({"siteId": id, "siteName": name, "reason": "notChecked"}));
            continue;
        }
        // Only complete local days, pinned in links even across midnight and DST.
        let window = zone.parse::<chrono_tz::Tz>().ok().and_then(|tz| {
            let today = now.with_timezone(&tz).date_naive();
            let from = today - ChronoDuration::days(days);
            let to = today - ChronoDuration::days(1);
            date_bounds(from, to, zone)
                .ok()
                .map(|bounds| (from, to, bounds))
        });
        let Some((from, to, bounds)) = window else {
            partial.push(json!({"siteId": id, "siteName": name, "reason": "unavailable"}));
            continue;
        };
        let full_history = *retained <= bounds.2;
        match site_attention(pool, *id, days, bounds, full_history, sort).await {
            Ok(drafts) => {
                if !full_history {
                    partial.push(json!({"siteId": id, "siteName": name, "reason": "shortHistory"}));
                }
                findings.extend(
                    drafts
                        .into_iter()
                        .map(|draft| (*id, name.clone(), draft, from, to)),
                );
            }
            Err(error) => {
                tracing::warn!(site = %id, ?error, "attention checks failed");
                partial.push(json!({"siteId": id, "siteName": name, "reason": "unavailable"}));
            }
        }
    }
    rank(
        &mut findings,
        sort,
        |item| &item.2,
        |item| {
            format!(
                "{}\u{0}{}\u{0}{}",
                item.1.to_lowercase(),
                item.0,
                item.2.title
            )
        },
    );
    let findings: Vec<Value> = findings
        .into_iter()
        .map(|(site_id, site_name, draft, from, to)| {
            let filter = draft
                .link
                .filter
                .as_ref()
                .map(|(dimension, value)| json!({"dimension": dimension, "value": value}));
            let mut value = serde_json::to_value(&draft).unwrap_or(Value::Null);
            value["siteId"] = json!(site_id);
            value["siteName"] = json!(site_name);
            if draft.link.view != "settings" {
                value["link"]["from"] = json!(from);
                value["link"]["to"] = json!(to);
            }
            value["link"]["filter"] = filter.unwrap_or(Value::Null);
            value
        })
        .collect();
    Ok(json!({
        "days": days,
        "sort": if sort == Sort::Priority { "priority" } else { "opportunity" },
        "checkedAt": now,
        "sitesChecked": sites.len().min(MAX_ATTENTION_SITES),
        "findings": findings,
        "partial": partial,
    }))
}

/// Human page views from $2 to $5, split at $3, with each one's channel (internal hosts at $4).
pub(super) fn attention_events() -> String {
    format!(
        "WITH e AS (SELECT visitor_id, occurred_at >= $3 AS cur, \
           coalesce(nullif(rtrim(path,'/'),''),'/') AS path, \
           rtrim(lower(referrer_host),'.') AS host, {CHANNEL_SQL_AT_4} AS channel \
         FROM events WHERE site_id=$1 AND traffic_class='human' AND event_name='pageview' \
           AND occurred_at >= $2 AND occurred_at < $5)"
    )
}

async fn site_attention(
    pool: &PgPool,
    site: Uuid,
    days: i64,
    (split, end, start): (DateTime<Utc>, DateTime<Utc>, DateTime<Utc>),
    full_history: bool,
    sort: crate::attention::Sort,
) -> Result<Vec<crate::attention::Draft>, ApiError> {
    use crate::attention as a;
    let t = a::DEFAULT_THRESHOLDS;
    let mut out = vec![];
    // Tracking health uses the same cadence assessment as the site's own health panel.
    let health = collection_health(pool, site).await?;
    if let Some(cadence) = &health.cadence {
        let input = a::OutageInput {
            state: cadence["state"].as_str().unwrap_or_default(),
            silent_minutes: cadence["silentMinutes"].as_i64(),
            expected_events: cadence["expectedEvents"].as_f64(),
            summary: cadence["summary"].as_str().unwrap_or_default(),
            remedy: cadence["remedies"][0].as_str(),
        };
        out.extend(a::outage_finding(&input, days));
    }
    // Comparing against a period the site has no complete history for would look like growth.
    if !full_history {
        return Ok(out);
    }
    let hosts = internal_referrer_hosts(pool, site).await?;
    let events = attention_events();
    let (visitors, previous, ai, ai_previous): (i64, i64, i64, i64) = sqlx::query_as(&format!(
        "{events} SELECT count(DISTINCT visitor_id) FILTER (WHERE cur), \
           count(DISTINCT visitor_id) FILTER (WHERE NOT cur), \
           count(DISTINCT visitor_id) FILTER (WHERE cur AND channel='AI Assistants'), \
           count(DISTINCT visitor_id) FILTER (WHERE NOT cur AND channel='AI Assistants') FROM e"
    ))
    .bind(site)
    .bind(start)
    .bind(split)
    .bind(&hosts)
    .bind(end)
    .fetch_one(pool)
    .await?;
    out.extend(a::traffic_finding(
        visitors as f64,
        previous as f64,
        days,
        &t,
    ));
    out.extend(a::ai_finding(ai as f64, ai_previous as f64, days, &t));

    // Stream candidates: limiting by prior volume can hide a steep decline on a smaller page.
    let page_sql = format!(
        "{events} SELECT path, count(DISTINCT visitor_id) FILTER (WHERE cur)::float8, \
           count(DISTINCT visitor_id) FILTER (WHERE NOT cur)::float8 \
         FROM e WHERE channel='Organic Search' GROUP BY path \
         HAVING count(DISTINCT visitor_id) FILTER (WHERE NOT cur) >= $6"
    );
    let mut pages = sqlx::query_as::<_, (String, f64, f64)>(&page_sql)
        .bind(site)
        .bind(start)
        .bind(split)
        .bind(&hosts)
        .bind(end)
        .bind(t.min_segment_visitors as i64)
        .fetch(pool);
    let mut organic = Vec::new();
    while let Some(row) = tokio_stream::StreamExt::next(&mut pages).await {
        organic.extend(a::organic_findings(&[row?], days, &t, sort));
        if organic.len() > a::MAX_PER_KIND {
            a::keep_top(&mut organic, sort);
        }
    }
    drop(pages);
    out.extend(organic);

    // Compare only the period for which we verified retained history.
    let referrers: Vec<(String, f64, f64)> = sqlx::query_as(&format!(
        "{events} SELECT host, count(DISTINCT visitor_id) FILTER (WHERE cur)::float8, \
           count(*) FILTER (WHERE NOT cur)::float8 \
         FROM e WHERE host IS NOT NULL AND host<>'' AND channel NOT IN ('Internal','Direct') \
         GROUP BY host HAVING count(DISTINCT visitor_id) FILTER (WHERE cur) >= $6 \
           AND count(*) FILTER (WHERE NOT cur) = 0 ORDER BY 2 DESC, host LIMIT 200"
    ))
    .bind(site)
    .bind(start)
    .bind(split)
    .bind(&hosts)
    .bind(end)
    .bind(t.min_new_referral_visitors as i64)
    .fetch_all(pool)
    .await?;
    out.extend(a::referral_findings(&referrers, days, &t, sort));

    // derive_ids limits a session to one 30-minute bucket. Include that lookback
    // before selecting the first page view, then exclude carry-in sessions.
    let devices: Vec<a::DeviceRow> = sqlx::query_as(
        "WITH s AS (SELECT DISTINCT ON (session_id) session_id, occurred_at AS started, occurred_at >= $3 AS cur, \
             lower(COALESCE(device_type,'unknown')) device \
           FROM events WHERE site_id=$1 AND traffic_class='human' AND event_name='pageview' \
             AND occurred_at >= $2::timestamptz - interval '30 minutes' AND occurred_at < $4 ORDER BY session_id, occurred_at, id), \
         c AS (SELECT DISTINCT e.session_id FROM goal_completions gc JOIN events e ON e.id=gc.event_id \
           WHERE gc.site_id=$1 AND e.site_id=$1 AND e.traffic_class='human' \
             AND gc.occurred_at >= $2 AND gc.occurred_at < $4) \
         SELECT device, count(*) FILTER (WHERE cur)::float8, \
           count(c.session_id) FILTER (WHERE cur)::float8, \
           count(*) FILTER (WHERE NOT cur)::float8, \
           count(c.session_id) FILTER (WHERE NOT cur)::float8 \
         FROM s LEFT JOIN c USING (session_id) WHERE s.started >= $2 GROUP BY device",
    )
    .bind(site)
    .bind(start)
    .bind(split)
    .bind(end)
    .fetch_all(pool)
    .await?;
    out.extend(a::device_findings(&devices, days, &t, sort));
    Ok(out)
}
