//! Aggregate heatmaps: choosing the enabled pages (owners and admins), adding a tracker report
//! to the daily counters, and the thresholded report (any member).
use super::*;
use crate::heatmaps::{
    displayed, normalize_page, Bins, COLUMNS, MAX_PAGES, MIN_COUNT, MIN_VIEWS, RETENTION_DAYS,
    ROWS, VIEWPORTS,
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/sites/{site_id}/heatmap-pages", put(update_pages))
        .route("/api/sites/{site_id}/heatmaps", get(report))
}

/// Excluded-path rules may be written with or without the trailing slash heatmap paths omit.
fn excluded(patterns: &[String], page: &str) -> bool {
    path_excluded(patterns, page) || path_excluded(patterns, &format!("{page}/"))
}

/// Replaces the enabled pages. Pages no longer listed stop collecting and lose their data.
async fn update_pages(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Json(input): Json<HeatmapPagesInput>,
) -> Result<Json<Site>, ApiError> {
    require_site(&state.pool, user, site, true).await?;
    if input.paths.len() > MAX_PAGES {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_PAGES} heatmap pages are allowed"
        )));
    }
    let mut tx = state.pool.begin().await?;
    let excluded_paths: Vec<String> =
        sqlx::query_scalar("SELECT excluded_paths FROM sites WHERE id=$1 FOR NO KEY UPDATE")
            .bind(site)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let mut paths = Vec::new();
    for path in &input.paths {
        let page = normalize_page(path.trim()).ok_or_else(|| {
            ApiError::BadRequest(format!(
                "{path}: heatmaps need an exact public page path, without wildcards; sign-in, account, checkout and other private pages are not allowed"
            ))
        })?;
        if excluded(&excluded_paths, &page) {
            return Err(ApiError::BadRequest(format!(
                "{path}: this page is excluded from collection"
            )));
        }
        if !paths.contains(&page) {
            paths.push(page);
        }
    }
    sqlx::query("UPDATE sites SET heatmap_paths=$2,updated_at=now() WHERE id=$1")
        .bind(site)
        .bind(&paths)
        .execute(&mut *tx)
        .await?;
    // The site row lock waited for reports being recorded, so this sees all of them.
    sqlx::query("DELETE FROM heatmap_bins WHERE site_id=$1 AND path<>ALL($2)")
        .bind(site)
        .bind(&paths)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(fetch_site(&state.pool, site).await?))
}

/// Adds one page view's bins to today's counters when its page is enabled right now. Settings
/// are read under a row lock instead of the collector's cache, so an opt-out is immediate.
pub(super) async fn record(
    pool: &PgPool,
    site: Uuid,
    url: &Url,
    bins: &Bins,
) -> Result<(), ApiError> {
    let Some(page) = normalize_page(url.path()) else {
        return Ok(());
    };
    let mut tx = pool.begin().await?;
    let settings: Option<(String, Vec<String>, NaiveDate)> = sqlx::query_as(
        "SELECT domain,excluded_paths,(now() AT TIME ZONE timezone)::date
         FROM sites WHERE id=$1 AND $2=ANY(heatmap_paths) FOR SHARE",
    )
    .bind(site)
    .bind(&page)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((domain, excluded_paths, day)) = settings else {
        return Ok(());
    };
    // Other subdomains, such as a signed-in app, can share a path with the public site.
    fn bare(host: &str) -> &str {
        host.strip_prefix("www.").unwrap_or(host)
    }
    if url.host_str().map(bare) != Some(bare(&domain)) || excluded(&excluded_paths, &page) {
        return Ok(());
    }
    // Always the same order (clicks ascending, then depth), so concurrent reports cannot deadlock.
    let mut cells = bins.clicks.clone();
    cells.push(bins.depth);
    sqlx::query(
        "INSERT INTO heatmap_bins(site_id,day,path,viewport,kind,bin,views)
         SELECT $1::uuid,$2::date,$3::text,$4::text,
                CASE WHEN n=cardinality($5::int2[]) THEN 'scroll' ELSE 'click' END,bin,1
         FROM unnest($5::int2[]) WITH ORDINALITY AS u(bin,n) ORDER BY n
         ON CONFLICT(site_id,path,viewport,day,kind,bin)
           DO UPDATE SET views=heatmap_bins.views+1",
    )
    .bind(site)
    .bind(day)
    .bind(&page)
    .bind(bins.viewport)
    .bind(&cells)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
struct HeatmapQuery {
    from: NaiveDate,
    to: NaiveDate,
    path: Option<String>,
    viewport: Option<String>,
}

async fn report(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<HeatmapQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&state.pool, user, site, false).await?;
    bounds(&state.pool, site, q.from, q.to).await?;
    let viewport = q.viewport.as_deref().filter(|v| !v.is_empty());
    if viewport.is_some_and(|v| !VIEWPORTS.contains(&v)) {
        return Err(ApiError::BadRequest(
            "viewport must be mobile, tablet, desktop or wide".into(),
        ));
    }
    let (pages, retention, oldest): (Vec<String>, i32, NaiveDate) = sqlx::query_as(
        "SELECT heatmap_paths,LEAST(retention_days,$2),
                (now() AT TIME ZONE timezone)::date-LEAST(retention_days,$2)+1
         FROM sites WHERE id=$1",
    )
    .bind(site)
    .bind(RETENTION_DAYS)
    .fetch_one(&state.pool)
    .await?;
    let path = match q.path.as_deref().filter(|p| !p.is_empty()) {
        Some(path) => Some(
            normalize_page(path)
                .filter(|page| pages.contains(page))
                .ok_or_else(|| {
                    ApiError::BadRequest("heatmaps are not enabled for this page".into())
                })?,
        ),
        None => pages.first().cloned(),
    };
    let rows: Vec<(String, String, i16, i64)> = sqlx::query_as(
        "SELECT viewport,kind,bin,sum(views)::int8 FROM heatmap_bins
         WHERE site_id=$1 AND path=$2 AND day>=GREATEST($3::date,$5::date) AND day<=$4
         GROUP BY viewport,kind,bin ORDER BY viewport,kind,bin",
    )
    .bind(site)
    .bind(path.as_deref())
    .bind(q.from)
    .bind(q.to)
    .bind(oldest)
    .fetch_all(&state.pool)
    .await?;

    // Every view records exactly one scroll depth, so those counts add up to the sampled views.
    let total = |viewport: &str| -> i64 {
        rows.iter()
            .filter(|(v, kind, ..)| v == viewport && kind == "scroll")
            .map(|row| row.3)
            .sum()
    };
    let visible = |views: i64| (views >= MIN_VIEWS).then(|| displayed(views)).flatten();
    let viewport = viewport.unwrap_or_else(|| {
        // Desktop unless another class has more views; ties keep desktop.
        VIEWPORTS
            .into_iter()
            .max_by_key(|v| (visible(total(v)), *v == "desktop"))
            .unwrap_or("desktop")
    });
    let views = visible(total(viewport));
    let mut clicks = Vec::new();
    let mut withheld = false;
    let mut depths = [0_i64; ROWS as usize];
    if views.is_some() {
        for (_, kind, bin, count) in rows.iter().filter(|row| row.0 == viewport) {
            if kind == "scroll" {
                depths[*bin as usize] = *count;
            } else if let Some(count) = displayed(*count) {
                clicks.push(json!({"row":bin / COLUMNS,"column":bin % COLUMNS,"views":count}));
            } else {
                withheld = true;
            }
        }
    }
    let scroll: Vec<Value> = (0..ROWS as usize)
        .filter(|_| views.is_some())
        .map(|row| json!({"row":row,"views":displayed(depths[row..].iter().sum())}))
        .collect();
    let viewports: Vec<Value> = VIEWPORTS
        .into_iter()
        .map(|v| json!({"viewport":v,"views":visible(total(v))}))
        .collect();
    Ok(Json(json!({
        "from": q.from,
        "to": q.to,
        "pages": pages,
        "path": path,
        "viewport": viewport,
        "viewports": viewports,
        "columns": COLUMNS,
        "rows": ROWS,
        "minViews": MIN_VIEWS,
        "minCount": MIN_COUNT,
        "retentionDays": retention,
        "sufficient": views.is_some(),
        "views": views,
        "clicks": clicks,
        "clicksWithheld": withheld,
        "scroll": scroll,
    })))
}
