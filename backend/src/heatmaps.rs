//! Opt-in aggregate heatmaps: coarse click and scroll bins for explicitly enabled public pages.
//!
//! The browser tracker sends one `$heatmap` report per sampled page view. The collector adds it
//! to daily counters and discards it: no event, visitor, element or DOM content is stored. The
//! grid and page rules mirror `tracker/src/heatmap.ts`; `tracker/tests/fixtures/heatmap.json`
//! checks both.
use serde_json::Value;

/// Reserved collector event name. Server ingestion rejects `$` in names.
pub const HEATMAP_EVENT: &str = "$heatmap";
pub const COLUMNS: i16 = 10;
pub const ROWS: i16 = 20;
/// Most distinct cells one page view may report.
pub const MAX_CELLS: usize = 40;
pub const VIEWPORTS: [&str; 4] = ["mobile", "tablet", "desktop", "wide"];
/// Most pages a site can enable.
pub const MAX_PAGES: usize = 20;
/// Fewest sampled page views for which a page and viewport class show anything.
pub const MIN_VIEWS: i64 = 20;
/// Fewest page views for which one bin is shown; larger counts are rounded down to a multiple
/// of it, so comparing overlapping date ranges does not reveal single views.
pub const MIN_COUNT: i64 = 5;
/// Longest a daily counter is kept; a shorter site retention applies first.
pub const RETENTION_DAYS: i32 = 90;

/// Path segments of signed-in, transactional or personal pages, compared without extension,
/// `-` and `_`.
const PRIVATE_SEGMENTS: &str = "login logout logon signin signup signout sso oauth oauth2 \
    register registration account accounts admin administrator wpadmin wplogin app dashboard \
    portal profile profiles settings preferences checkout cart basket payment payments pay \
    billing invoice invoices order orders user users member members message messages inbox \
    unsubscribe";

fn private_segment(part: &str) -> bool {
    let bytes = part.as_bytes();
    let name = part
        .to_ascii_lowercase()
        .split('.')
        .next()
        .unwrap_or_default()
        .replace(['-', '_'], "");
    PRIVATE_SEGMENTS.split(' ').any(|private| private == name)
        // Record numbers and hexadecimal ids identify one person's or customer's page.
        || bytes.windows(6).any(|run| run.iter().all(u8::is_ascii_digit))
        || (bytes.len() >= 16
            && bytes.iter().any(u8::is_ascii_digit)
            && bytes.iter().all(|b| b.is_ascii_hexdigit() || *b == b'-'))
}

/// The stored form of an exact page path, or `None` when it may never have a heatmap.
pub fn normalize_page(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let trimmed = path.trim_end_matches('/');
    let page = if trimmed.is_empty() { "/" } else { trimmed };
    (page.len() <= 512
        && crate::privacy::is_safe_path(page)
        && !page.split('/').any(private_segment))
    .then(|| page.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bins {
    pub viewport: &'static str,
    /// Distinct cells in ascending order.
    pub clicks: Vec<i16>,
    /// Deepest grid row seen.
    pub depth: i16,
}

/// Parses a report strictly: anything but the three expected bins refuses the whole report.
pub fn parse_bins(properties: &Value) -> Option<Bins> {
    let object = properties.as_object().filter(|o| o.len() == 3)?;
    let viewport = object.get("viewport")?.as_str()?;
    let viewport = VIEWPORTS.into_iter().find(|v| *v == viewport)?;
    let depth = i16::try_from(object.get("depth")?.as_i64()?).ok()?;
    let raw = object.get("clicks")?.as_str()?;
    let mut clicks: Vec<i16> = Vec::new();
    for cell in raw.split(',').filter(|_| !raw.is_empty()) {
        if clicks.len() == MAX_CELLS || !cell.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let cell = cell.parse().ok().filter(|c| *c < COLUMNS * ROWS)?;
        if clicks.last().is_some_and(|last| *last >= cell) {
            return None;
        }
        clicks.push(cell);
    }
    (0..ROWS).contains(&depth).then_some(Bins {
        viewport,
        clicks,
        depth,
    })
}

/// A count as reports show it: withheld below `MIN_COUNT`, otherwise rounded down.
pub fn displayed(views: i64) -> Option<i64> {
    (views >= MIN_COUNT).then_some(views / MIN_COUNT * MIN_COUNT)
}
