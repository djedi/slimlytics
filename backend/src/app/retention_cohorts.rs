//! Return cohort report: per UTC day and pooled, always computed from raw events so deletions
//! and retention apply immediately. Aggregates only; readable by any member.
use super::*;
use crate::retention_cohorts::{
    cell, day_start, day_status, long_term, DayStatus, COHORT_SQL, INACTIVITY_MINUTES, INTERVALS,
    MIN_ELIGIBLE,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/sites/{site_id}/retention-cohorts", get(report))
}

#[derive(Deserialize)]
struct CohortQuery {
    from: NaiveDate,
    to: NaiveDate,
}

/// Visitors who entered, then (eligible, returned) per interval.
#[derive(Clone, Copy, Default)]
struct Counts {
    visitors: i64,
    intervals: [(i64, i64); INTERVALS.len()],
}

impl Counts {
    fn cells(&self, status: DayStatus) -> Vec<Value> {
        INTERVALS
            .iter()
            .zip(self.intervals)
            .map(|(interval, (eligible, returned))| cell(interval, status, eligible, returned))
            .collect()
    }
}

async fn report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<CohortQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    // Identifiers rotate at UTC midnight, so cohort days are UTC whatever the site's timezone.
    let (start, end, _) =
        date_bounds(q.from, q.to, "UTC").map_err(|m| ApiError::BadRequest(m.into()))?;
    let (now, history_start, excluded): (DateTime<Utc>, DateTime<Utc>, Vec<String>) =
        sqlx::query_as(
            "SELECT now(), GREATEST(tracking_history_start,
                    now() - make_interval(days => retention_days)), excluded_paths
             FROM sites WHERE id=$1",
        )
        .bind(site)
        .fetch_one(&s.pool)
        .await?;
    let days: Vec<(NaiveDate, DayStatus)> = q
        .from
        .iter_days()
        .take_while(|day| *day <= q.to)
        .map(|day| (day, day_status(day, now, history_start)))
        .collect();

    // Expired days always come first; read only what will be shown.
    let first = days.iter().find(|(_, st)| *st != DayStatus::Expired);
    let start = first.map_or(end, |(day, _)| day_start(*day).max(start));
    let rows: Vec<(NaiveDate, i64, i64, i64, i64)> = sqlx::query_as(COHORT_SQL)
        .bind(site)
        .bind(start)
        .bind(end)
        .bind(exclusion_patterns(&excluded))
        .bind(INACTIVITY_MINUTES)
        .bind(INTERVALS.map(|i| i.start_minutes))
        .bind(INTERVALS.map(|i| i.end_minutes))
        .fetch_all(&s.pool)
        .await?;
    let mut by_day: HashMap<NaiveDate, Counts> = HashMap::new();
    for (day, number, visitors, eligible, returned) in rows {
        let counts = by_day.entry(day).or_default();
        counts.visitors = visitors;
        counts.intervals[number as usize - 1] = (eligible, returned);
    }

    let mut pooled = Counts::default();
    let mut cohorts = Vec::with_capacity(days.len());
    for (day, status) in &days {
        let counts = by_day.get(day).copied().unwrap_or_default();
        if *status == DayStatus::Complete {
            for (sum, (eligible, returned)) in pooled.intervals.iter_mut().zip(counts.intervals) {
                sum.0 += eligible;
                sum.1 += returned;
            }
        }
        cohorts.push(json!({
            "date": day,
            "status": status.name(),
            "reason": status.reason(),
            "visitors": (*status != DayStatus::Expired).then_some(counts.visitors),
            "intervals": counts.cells(*status),
        }));
    }
    let any = |status| days.iter().any(|(_, st)| *st == status);
    let pooled_status = if any(DayStatus::Complete) {
        DayStatus::Complete
    } else if any(DayStatus::Incomplete) {
        DayStatus::Incomplete
    } else {
        DayStatus::Expired
    };

    Ok(Json(json!({
        "from": q.from,
        "to": q.to,
        "timezone": "UTC",
        "minEligible": MIN_ELIGIBLE,
        "inactivityMinutes": INACTIVITY_MINUTES,
        "intervals": INTERVALS.iter().map(|i| json!({
            "key": i.key, "startMinutes": i.start_minutes, "endMinutes": i.end_minutes,
        })).collect::<Vec<_>>(),
        "summary": pooled.cells(pooled_status),
        "cohorts": cohorts,
        "longTerm": long_term(),
    })))
}
