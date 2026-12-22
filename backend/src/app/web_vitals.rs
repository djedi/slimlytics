//! Core Web Vitals report: p75 LCP, INP and CLS with sample counts and coverage, overall, by
//! device, by page and per site-local day. `device` and `path` filters narrow every section,
//! so the daily trend can be read for one device class or one page. Readable by any member.
use super::*;
use crate::web_vitals::{summaries, MIN_SAMPLES, WEB_VITAL_EVENT};
use std::collections::BTreeMap;

const DEVICES: &[&str] = &["desktop", "mobile", "tablet", "unknown"];
const PAGE_LIMIT: usize = 25;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/sites/{site_id}/web-vitals", get(report))
}

#[derive(Deserialize)]
struct VitalsQuery {
    from: NaiveDate,
    to: NaiveDate,
    device: Option<String>,
    path: Option<String>,
}

/// grouping level, device, path, local day, metric, samples, p75.
type VitalRow = (
    i32,
    Option<String>,
    Option<String>,
    Option<NaiveDate>,
    String,
    i64,
    Option<f64>,
);

// Bit order of GROUPING(device, path, day): set bits are the columns rolled up.
const OVERALL: i32 = 0b111;
const BY_DEVICE: i32 = 0b011;
const BY_PATH: i32 = 0b101;
const BY_DAY: i32 = 0b110;

async fn report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<VitalsQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let device = q.device.filter(|d| !d.is_empty());
    if device.as_deref().is_some_and(|d| !DEVICES.contains(&d)) {
        return Err(ApiError::BadRequest(
            "device must be desktop, mobile, tablet or unknown".into(),
        ));
    }
    let path = q.path.filter(|p| !p.is_empty());
    if path
        .as_deref()
        .is_some_and(|p| !p.starts_with('/') || p.len() > 1500)
    {
        return Err(ApiError::BadRequest("path must start with /".into()));
    }
    let ((start, end, _), timezone) = bounds(&s.pool, site, q.from, q.to).await?;

    let vitals = sqlx::query_as::<_, VitalRow>(
        "WITH v AS (
           SELECT lower(COALESCE(device_type,'unknown')) device, path,
                  (occurred_at AT TIME ZONE $4)::date AS day,
                  properties->>'metric' metric,
                  CASE WHEN jsonb_typeof(properties->'value')='number'
                       THEN (properties->'value')::float8 END AS value
           FROM events
           WHERE site_id=$1 AND event_name=$5 AND occurred_at >= $2 AND occurred_at < $3
             AND traffic_class='human'
             AND ($6::text IS NULL OR lower(COALESCE(device_type,'unknown'))=$6)
             AND ($7::text IS NULL OR path=$7)
         )
         SELECT GROUPING(device,path,day)::int4, device, path, day, metric,
                count(*)::int8, percentile_cont(0.75) WITHIN GROUP (ORDER BY value)
         FROM v WHERE metric IN ('LCP','INP','CLS') AND value IS NOT NULL
         GROUP BY GROUPING SETS ((metric),(metric,device),(metric,path),(metric,day))",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .bind(&timezone)
    .bind(WEB_VITAL_EVENT)
    .bind(device.as_deref())
    .bind(path.as_deref())
    .fetch_all(&s.pool);
    let views = sqlx::query_as::<_, (i32, Option<String>, Option<String>, i64)>(
        "SELECT GROUPING(device,path)::int4, device, path, count(*)::int8 FROM (
           SELECT lower(COALESCE(device_type,'unknown')) device, path FROM events
           WHERE site_id=$1 AND event_name='pageview' AND occurred_at >= $2 AND occurred_at < $3
             AND traffic_class='human'
             AND ($4::text IS NULL OR lower(COALESCE(device_type,'unknown'))=$4)
             AND ($5::text IS NULL OR path=$5)
         ) p GROUP BY GROUPING SETS ((),(device),(path))",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .bind(device.as_deref())
    .bind(path.as_deref())
    .fetch_all(&s.pool);
    let (vitals, views) = tokio::try_join!(vitals, views)?;

    let mut total_views = 0;
    let mut device_views = HashMap::new();
    let mut path_views = HashMap::new();
    for (level, d, p, count) in views {
        match (level, d, p) {
            (0b11, _, _) => total_views = count,
            (0b01, Some(d), _) => {
                device_views.insert(d, count);
            }
            (0b10, _, Some(p)) => {
                path_views.insert(p, count);
            }
            _ => {}
        }
    }

    type Rows = Vec<(String, i64, Option<f64>)>;
    let mut overall: Rows = Vec::new();
    let mut by_device: BTreeMap<String, Rows> = BTreeMap::new();
    let mut by_path: HashMap<String, Rows> = HashMap::new();
    let mut by_day: BTreeMap<NaiveDate, Rows> = BTreeMap::new();
    for (level, d, p, day, metric, samples, p75) in vitals {
        let row = (metric, samples, p75);
        match (level, d, p, day) {
            (OVERALL, ..) => overall.push(row),
            (BY_DEVICE, Some(d), ..) => by_device.entry(d).or_default().push(row),
            (BY_PATH, _, Some(p), _) => by_path.entry(p).or_default().push(row),
            (BY_DAY, _, _, Some(day)) => by_day.entry(day).or_default().push(row),
            _ => {}
        }
    }
    fn as_refs(rows: &[(String, i64, Option<f64>)]) -> Vec<(&str, i64, Option<f64>)> {
        rows.iter().map(|(m, n, p)| (m.as_str(), *n, *p)).collect()
    }
    // Page loads with any vital ≈ the most-sampled metric (CLS is reported on every load that
    // supports it, LCP on most). Coverage is that share of page views.
    let sampled = |rows: &Rows| rows.iter().map(|r| r.1).max().unwrap_or(0);
    let coverage = |rows: &Rows, views: i64| {
        let share = sampled(rows) as f64 / views.max(1) as f64;
        (views > 0).then(|| (share.min(1.0) * 10_000.0).round() / 10_000.0)
    };

    let devices: Vec<Value> = by_device
        .iter()
        .map(|(d, rows)| {
            let views = device_views.get(d).copied().unwrap_or(0);
            json!({"device": d, "pageViews": views, "coverage": coverage(rows, views),
                   "metrics": summaries(as_refs(rows))})
        })
        .collect();
    let mut pages: Vec<(&String, &Rows)> = by_path.iter().collect();
    pages.sort_by(|a, b| sampled(b.1).cmp(&sampled(a.1)).then_with(|| a.0.cmp(b.0)));
    let pages: Vec<Value> = pages
        .into_iter()
        .take(PAGE_LIMIT)
        .map(|(p, rows)| {
            let views = path_views.get(p).copied().unwrap_or(0);
            json!({"path": p, "pageViews": views, "coverage": coverage(rows, views),
                   "metrics": summaries(as_refs(rows))})
        })
        .collect();
    let empty = Rows::new();
    let trend: Vec<Value> = q
        .from
        .iter_days()
        .take_while(|day| *day <= q.to)
        .map(|day| {
            let rows = by_day.get(&day).unwrap_or(&empty);
            json!({"date": day, "metrics": summaries(as_refs(rows))})
        })
        .collect();

    Ok(Json(json!({
        "from": q.from,
        "to": q.to,
        "device": device,
        "path": path,
        "minSamples": MIN_SAMPLES,
        "pageViews": total_views,
        "coverage": if sampled(&overall) == 0 { None } else { coverage(&overall, total_views) },
        "metrics": summaries(as_refs(&overall)),
        "devices": devices,
        "pages": pages,
        "trend": trend,
    })))
}
