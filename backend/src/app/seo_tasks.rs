//! SEO tasks: findings from the SEO opportunities and search landings reports, stored per site
//! with snooze, dismiss, complete and reopen, an append-only history and an observational
//! before/after follow-up for completed tasks. Logic lives in `crate::seo_tasks`.
//!
//! Any site member can list and read tasks; changing them (refresh or actions) needs a non-viewer
//! role. Non-members get 404.
use super::*;
use crate::seo_tasks::{
    dedupe_key, effective_status, follow_up, task_candidates, SubjectWindow, TaskKind,
    FOLLOW_UP_DAYS,
};

const MAX_NOTE: usize = 500;
const MAX_SNOOZE_DAYS: i64 = 365;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/sites/{site_id}/seo-tasks", get(list_tasks))
        .route(
            "/api/sites/{site_id}/seo-tasks/refresh",
            post(refresh_tasks),
        )
        .route(
            "/api/sites/{site_id}/seo-tasks/{task_id}",
            get(task_detail).patch(update_task),
        )
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: Uuid,
    source: String,
    kind: String,
    subject: String,
    status: String,
    snoozed_until: Option<NaiveDate>,
    potential_clicks: f64,
    recommended_action: String,
    supporting_queries: Vec<String>,
    supporting_pages: Vec<String>,
    evidence: Value,
    occurrences: i32,
    first_period_to: NaiveDate,
    last_period_from: NaiveDate,
    last_period_to: NaiveDate,
    completed_at: Option<DateTime<Utc>>,
    baseline: Option<Value>,
    measured_follow_up: Option<Value>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

type ExistingTask = (Uuid, String, Option<DateTime<Utc>>, NaiveDate);
type HistoryRow = (
    String,
    Option<String>,
    Option<NaiveDate>,
    Option<NaiveDate>,
    Option<f64>,
    DateTime<Utc>,
);

const TASK_COLUMNS: &str = "id,source,kind,subject,status,snoozed_until,potential_clicks,
    recommended_action,supporting_queries,supporting_pages,evidence,occurrences,first_period_to,
    last_period_from,last_period_to,completed_at,baseline,measured_follow_up,created_at,updated_at";

fn today() -> NaiveDate {
    Utc::now().date_naive()
}

fn task_json(task: &TaskRow, today: NaiveDate) -> Value {
    let status = effective_status(&task.status, task.snoozed_until, today);
    json!({
        "id": task.id,
        "source": task.source,
        "kind": task.kind,
        "subject": task.subject,
        "status": status,
        "snoozedUntil": (status == "snoozed").then_some(task.snoozed_until).flatten(),
        "potentialClicks": task.potential_clicks,
        "recommendedAction": task.recommended_action,
        "supportingQueries": task.supporting_queries,
        "supportingPages": task.supporting_pages,
        "evidence": task.evidence,
        "occurrences": task.occurrences,
        "firstPeriodTo": task.first_period_to,
        "lastPeriodFrom": task.last_period_from,
        "lastPeriodTo": task.last_period_to,
        "completedAt": task.completed_at,
        "createdAt": task.created_at,
        "updatedAt": task.updated_at,
    })
}

fn status_rank(status: &str) -> u8 {
    match status {
        "open" => 0,
        "snoozed" => 1,
        "completed" => 2,
        _ => 3,
    }
}

async fn site_tasks(pool: &PgPool, site: Uuid, filter: Option<&str>) -> Result<Value, ApiError> {
    let rows: Vec<TaskRow> = sqlx::query_as(&format!(
        "SELECT {TASK_COLUMNS} FROM seo_tasks WHERE site_id=$1"
    ))
    .bind(site)
    .fetch_all(pool)
    .await?;
    let today = today();
    let mut tasks: Vec<Value> = rows
        .iter()
        .map(|task| task_json(task, today))
        .filter(|task| filter.is_none_or(|status| task["status"] == status))
        .collect();
    tasks.sort_by(|a, b| {
        let rank = |task: &Value| status_rank(task["status"].as_str().unwrap_or_default());
        let clicks = |task: &Value| task["potentialClicks"].as_f64().unwrap_or(0.0);
        rank(a)
            .cmp(&rank(b))
            .then_with(|| clicks(b).total_cmp(&clicks(a)))
            .then_with(|| a["subject"].as_str().cmp(&b["subject"].as_str()))
    });
    Ok(json!({ "tasks": tasks }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    status: Option<String>,
}

async fn list_tasks(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let filter = match q.status.as_deref() {
        None | Some("all") => None,
        Some(status @ ("open" | "snoozed" | "dismissed" | "completed")) => Some(status),
        Some(_) => return Err(ApiError::BadRequest("unknown status".into())),
    };
    let mut body = site_tasks(&s.pool, site, filter).await?;
    let can_edit: bool = sqlx::query_scalar(
        "SELECT role::text <> 'viewer' FROM site_memberships WHERE site_id=$1 AND user_id=$2",
    )
    .bind(site)
    .bind(u)
    .fetch_optional(&s.pool)
    .await?
    .ok_or(ApiError::NotFound)?;
    body["canEdit"] = json!(can_edit);
    Ok(Json(body))
}

/// Runs both SEO reports for `from..=to` and upserts their findings as tasks. A finding already
/// tracked updates its task; a new report period counts as another occurrence. Dismissed tasks
/// stay dismissed and snoozed ones stay snoozed. A completed task reopens (`recurred`) only when
/// the finding shows up in a period that starts after its completion date.
async fn refresh_tasks(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    // Reject stale reports if a connection changes during computation.
    let revisions: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT xmin::text FROM search_console_integrations WHERE site_id=$1),
                (SELECT xmin::text FROM bing_webmaster_integrations WHERE site_id=$1)",
    )
    .bind(site)
    .fetch_one(&s.pool)
    .await?;
    let opportunities = seo_opportunities_value(&s, site, q.from, q.to).await?;
    let landings = search_landings_value(&s, site, q.from, q.to).await?;
    let candidates = task_candidates(&opportunities, Some(&landings));

    let mut tx = s.pool.begin().await?;
    let current: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT xmin::text FROM search_console_integrations WHERE site_id=$1 FOR UPDATE),
                (SELECT xmin::text FROM bing_webmaster_integrations WHERE site_id=$1 FOR UPDATE)",
    )
    .bind(site)
    .fetch_one(&mut *tx)
    .await?;
    if revisions != current {
        return Err(ApiError::BadRequest(
            "Search integration changed; refresh again".into(),
        ));
    }
    for task in &candidates {
        let key = dedupe_key(&task.source, task.kind, &task.subject);
        let created: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO seo_tasks(site_id,source,kind,dedupe_key,subject,potential_clicks,
                 recommended_action,supporting_queries,supporting_pages,evidence,first_period_to,
                 last_period_from,last_period_to)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$12,$11,$12)
             ON CONFLICT (site_id,dedupe_key) DO NOTHING RETURNING id",
        )
        .bind(site)
        .bind(&task.source)
        .bind(task.kind.as_str())
        .bind(&key)
        .bind(&task.subject)
        .bind(task.potential_clicks)
        .bind(&task.recommended_action)
        .bind(&task.supporting_queries)
        .bind(&task.supporting_pages)
        .bind(&task.evidence)
        .bind(q.from)
        .bind(q.to)
        .fetch_optional(&mut *tx)
        .await?;
        let period = Some((q.from, q.to));
        if let Some(id) = created {
            let clicks = Some(task.potential_clicks);
            record(&mut tx, id, "created", None, None, period, clicks).await?;
            continue;
        }
        let existing: ExistingTask = sqlx::query_as(
            "SELECT id,status,completed_at,last_period_to FROM seo_tasks
             WHERE site_id=$1 AND dedupe_key=$2 FOR UPDATE",
        )
        .bind(site)
        .bind(&key)
        .fetch_one(&mut *tx)
        .await?;
        let (id, status, completed_at, last_to) = existing;
        if q.to < last_to {
            continue;
        }
        let new_period = q.to > last_to;
        let recurred =
            status == "completed" && completed_at.is_some_and(|at| q.from > at.date_naive());
        sqlx::query(
            "UPDATE seo_tasks SET
                subject=CASE WHEN status='completed' AND NOT $10 THEN subject ELSE $2 END,
                potential_clicks=$3,
                supporting_queries=CASE WHEN status='completed' AND NOT $10 THEN supporting_queries ELSE $4 END,
                supporting_pages=CASE WHEN status='completed' AND NOT $10 THEN supporting_pages ELSE $5 END,
                evidence=$6,
                 last_period_from=$7,
                 last_period_to=GREATEST(last_period_to,$9),
                 occurrences=occurrences + CASE WHEN $8 THEN 1 ELSE 0 END,
                 status=CASE WHEN $10 THEN 'open' ELSE status END,
                 completed_at=CASE WHEN $10 THEN NULL ELSE completed_at END,
                 baseline=CASE WHEN $10 THEN NULL ELSE baseline END,
                 measured_follow_up=CASE WHEN $10 THEN NULL ELSE measured_follow_up END,
                 updated_at=now()
             WHERE id=$1",
        )
        .bind(id)
        .bind(&task.subject)
        .bind(task.potential_clicks)
        .bind(&task.supporting_queries)
        .bind(&task.supporting_pages)
        .bind(&task.evidence)
        .bind(q.from)
        .bind(new_period)
        .bind(q.to)
        .bind(recurred)
        .execute(&mut *tx)
        .await?;
        if new_period || recurred {
            let action = if recurred { "recurred" } else { "detected" };
            let clicks = Some(task.potential_clicks);
            record(&mut tx, id, action, None, None, period, clicks).await?;
        }
    }
    tx.commit().await?;
    let mut body = site_tasks(&s.pool, site, None).await?;
    body["from"] = json!(q.from);
    body["to"] = json!(q.to);
    body["detected"] = json!(candidates.len());
    Ok(Json(body))
}

async fn record(
    tx: &mut Transaction<'_, Postgres>,
    task: Uuid,
    action: &str,
    actor: Option<Uuid>,
    note: Option<&str>,
    period: Option<(NaiveDate, NaiveDate)>,
    potential_clicks: Option<f64>,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO seo_task_events(task_id,action,actor_id,note,period_from,period_to,potential_clicks)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(task)
    .bind(action)
    .bind(actor)
    .bind(note)
    .bind(period.map(|p| p.0))
    .bind(period.map(|p| p.1))
    .bind(potential_clicks)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TaskAction {
    Snooze,
    Dismiss,
    Complete,
    Reopen,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskUpdate {
    action: TaskAction,
    /// Snooze length in days (1–365).
    days: Option<i64>,
    note: Option<String>,
}

async fn load_task(pool: &PgPool, site: Uuid, task: Uuid) -> Result<TaskRow, ApiError> {
    sqlx::query_as(&format!(
        "SELECT {TASK_COLUMNS} FROM seo_tasks WHERE site_id=$1 AND id=$2"
    ))
    .bind(site)
    .bind(task)
    .fetch_optional(pool)
    .await?
    .ok_or(ApiError::NotFound)
}

async fn update_task(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, task_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<TaskUpdate>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    let note = input
        .note
        .as_deref()
        .map(str::trim)
        .filter(|note| !note.is_empty());
    if note.is_some_and(|note| note.chars().count() > MAX_NOTE) {
        return Err(ApiError::BadRequest("note is too long".into()));
    }
    let today = today();
    let mut tx = s.pool.begin().await?;
    let task: TaskRow = sqlx::query_as(&format!(
        "SELECT {TASK_COLUMNS} FROM seo_tasks WHERE site_id=$1 AND id=$2 FOR UPDATE"
    ))
    .bind(site)
    .bind(task_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let action = match input.action {
        TaskAction::Complete if task.status == "completed" => {
            // A retry or stale editor must not reset this completion's measurement.
            tx.commit().await?;
            return Ok(Json(task_json(&task, today)));
        }
        TaskAction::Snooze => {
            let days = input
                .days
                .filter(|days| (1..=MAX_SNOOZE_DAYS).contains(days))
                .ok_or_else(|| ApiError::BadRequest("snooze needs 1–365 days".into()))?;
            sqlx::query(
                "UPDATE seo_tasks SET status='snoozed', snoozed_until=$2, completed_at=NULL,
                     baseline=NULL, measured_follow_up=NULL, updated_at=now() WHERE id=$1",
            )
            .bind(task.id)
            .bind(today + ChronoDuration::days(days))
            .execute(&mut *tx)
            .await?;
            "snoozed"
        }
        TaskAction::Dismiss => {
            sqlx::query(
                "UPDATE seo_tasks SET status='dismissed', snoozed_until=NULL, completed_at=NULL,
                     baseline=NULL, measured_follow_up=NULL, updated_at=now() WHERE id=$1",
            )
            .bind(task.id)
            .execute(&mut *tx)
            .await?;
            "dismissed"
        }
        TaskAction::Complete => {
            let baseline = subject_window(
                &mut tx,
                site,
                &task,
                today - ChronoDuration::days(FOLLOW_UP_DAYS),
                today - ChronoDuration::days(1),
            )
            .await?;
            sqlx::query(
                "UPDATE seo_tasks SET status='completed', snoozed_until=NULL, completed_at=now(),
                     baseline=$2, measured_follow_up=NULL, updated_at=now() WHERE id=$1",
            )
            .bind(task.id)
            .bind(serde_json::to_value(&baseline).map_err(|_| ApiError::Internal)?)
            .execute(&mut *tx)
            .await?;
            "completed"
        }
        TaskAction::Reopen => {
            sqlx::query(
                "UPDATE seo_tasks SET status='open', snoozed_until=NULL, completed_at=NULL,
                     baseline=NULL, measured_follow_up=NULL, updated_at=now() WHERE id=$1",
            )
            .bind(task.id)
            .execute(&mut *tx)
            .await?;
            "reopened"
        }
    };
    record(&mut tx, task.id, action, Some(u), note, None, None).await?;
    tx.commit().await?;
    let task = load_task(&s.pool, site, task_id).await?;
    Ok(Json(task_json(&task, today)))
}

/// The task's subject metrics from cached search rows for `from..=to`, with the engine's covered
/// days. Queries match exactly; pages match ignoring query strings and fragments.
async fn subject_window(
    conn: &mut sqlx::PgConnection,
    site: Uuid,
    task: &TaskRow,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<SubjectWindow, ApiError> {
    let days = if to < from {
        0
    } else {
        ((to - from).num_days() + 1) as usize
    };
    let kind = TaskKind::parse(&task.kind).ok_or(ApiError::Internal)?;
    let query = (!kind.subject_is_page())
        .then(|| task.supporting_queries.first().cloned())
        .flatten();
    let page = match kind {
        TaskKind::DecayingPage | TaskKind::InactivePage | TaskKind::WeakLanding => {
            task.supporting_pages.first().cloned()
        }
        _ => None,
    };
    if days == 0 || (query.is_none() && page.is_none()) {
        return Ok(SubjectWindow {
            from,
            to,
            days,
            covered_days: 0,
            clicks: 0.0,
            impressions: 0.0,
            position: None,
        });
    }
    type Totals = (Option<f64>, f64, Option<f64>);
    let (covered, (clicks, impressions, position)): (i64, Totals) = if task.source == "bing" {
        let covered: i64 = sqlx::query_scalar(
            "SELECT count(DISTINCT metric_date) FROM bing_webmaster_metrics
                 WHERE site_id=$1 AND kind='total' AND metric_date BETWEEN $2 AND $3",
        )
        .bind(site)
        .bind(from)
        .bind(to)
        .fetch_one(&mut *conn)
        .await?;
        let (bing_kind, value) = match (&query, &page) {
            (Some(query), _) => ("query", query.clone()),
            (None, Some(page)) => ("page", page.clone()),
            (None, None) => unreachable!(),
        };
        // Roughly weekly buckets: duplicate labels in one week cannot fill gaps.
        let (weeks, clicks, impressions, position): (i64, Option<f64>, f64, Option<f64>) = sqlx::query_as(
                "SELECT count(DISTINCT ((metric_date-$2::date)/7)),
                        sum(clicks)::float8, COALESCE(sum(impressions),0)::float8,
                        (sum(position*ranked_impressions)/NULLIF(sum(ranked_impressions),0))::float8
                 FROM bing_webmaster_metrics
                 WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3 AND kind=$4
                   AND CASE WHEN $4='page' THEN regexp_replace(value,'[?#].*$','') ELSE value END=$5",
            )
            .bind(site)
            .bind(from)
            .bind(to)
            .bind(bing_kind)
            .bind(value)
            .fetch_one(&mut *conn)
            .await?;
        (covered.min(weeks * 7), (clicks, impressions, position))
    } else {
        let (covered, clicks, impressions, position) = sqlx::query_as(
            "SELECT count(DISTINCT metric_date), sum(clicks)::float8, COALESCE(sum(impressions),0)::float8,
                        (sum(position*impressions)/NULLIF(sum(impressions),0))::float8
                 FROM search_console_metrics
                 WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3
                   AND ($4::text IS NULL OR query=$4)
                   AND ($5::text IS NULL OR regexp_replace(page,'[?#].*$','')=$5)",
        )
        .bind(site)
        .bind(from)
        .bind(to)
        .bind(&query)
        .bind(&page)
        .fetch_one(&mut *conn)
        .await?;
        (covered, (clicks, impressions, position))
    };
    Ok(SubjectWindow {
        from,
        to,
        days,
        // Site coverage alone cannot establish that this subject was reported.
        covered_days: if clicks.is_some() {
            covered.max(0) as usize
        } else {
            0
        },
        clicks: clicks.unwrap_or_default(),
        impressions,
        position,
    })
}

async fn task_detail(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((site, task_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let task = load_task(&s.pool, site, task_id).await?;
    let today = today();
    let history: Vec<HistoryRow> = sqlx::query_as(
        "SELECT action,note,period_from,period_to,potential_clicks,created_at
         FROM seo_task_events WHERE task_id=$1 ORDER BY id",
    )
    .bind(task.id)
    .fetch_all(&s.pool)
    .await?;
    let follow = match (&task.completed_at, &task.baseline, &task.measured_follow_up) {
        (Some(_), Some(_), Some(measured)) if task.status == "completed" => measured.clone(),
        (Some(at), Some(baseline), None) if task.status == "completed" => {
            let before: SubjectWindow =
                serde_json::from_value(baseline.clone()).map_err(|_| ApiError::Internal)?;
            let start = at.date_naive() + ChronoDuration::days(1);
            let end = (start + ChronoDuration::days(FOLLOW_UP_DAYS - 1)).min(today);
            let mut conn = s.pool.acquire().await?;
            let after = subject_window(&mut conn, site, &task, start, end).await?;
            let follow = follow_up(&before, &after);
            if follow["status"] == "measured" {
                // A later reader may race us, or the task may have transitioned meanwhile. The
                // conditional write makes the first measured observation authoritative for this
                // completion and never revives a result after a reset.
                let stored: Option<Value> = sqlx::query_scalar(
                    "UPDATE seo_tasks
                     SET measured_follow_up=COALESCE(measured_follow_up,$2), updated_at=now()
                     WHERE id=$1 AND status='completed' AND completed_at IS NOT DISTINCT FROM $3
                     RETURNING measured_follow_up",
                )
                .bind(task.id)
                .bind(&follow)
                .bind(at)
                .fetch_optional(&mut *conn)
                .await?
                .flatten();
                stored.unwrap_or(follow)
            } else {
                follow
            }
        }
        _ => Value::Null,
    };
    let mut body = task_json(&task, today);
    body["history"] = history
        .into_iter()
        .map(|(action, note, from, to, potential, at)| {
            json!({
                "action": action,
                "note": note,
                "periodFrom": from,
                "periodTo": to,
                "potentialClicks": potential,
                "createdAt": at,
            })
        })
        .collect();
    body["followUp"] = follow;
    Ok(Json(body))
}
