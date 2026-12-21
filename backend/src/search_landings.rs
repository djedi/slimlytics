//! Competing pages, weak landing matches and valuable organic landing pages, from cached Search
//! Console rows joined with Slimlytics' own cookieless sessions and goal completions.
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use url::Url;

use crate::search_console::{check, expected_ctr, CTR_CURVE};

/// One query and landing page's Search Console totals over a period.
#[derive(Clone, Debug)]
pub struct QueryPage {
    pub query: String,
    /// A sanitised absolute page URL.
    pub page: String,
    pub clicks: f64,
    pub impressions: f64,
    pub position: Option<f64>,
    pub ranked_impressions: f64,
}

/// Sessions whose first page view in the period came from Organic Search and landed on `path`,
/// and how many of them completed a goal later in the same session.
#[derive(Clone, Debug)]
pub struct OrganicLanding {
    pub path: String,
    pub sessions: f64,
    pub converting_sessions: f64,
}

/// Sample floors and rules for [`search_landings`], returned with every report.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LandingThresholds {
    /// Impressions a query (all pages) or a query-page pair needs before it is judged.
    pub min_query_impressions: f64,
    /// Share of a query's impressions a page needs to count as a competing page.
    pub min_competitor_share: f64,
    /// A landing is weak when its CTR is below this fraction of the benchmark for its position.
    pub weak_ctr_ratio: f64,
    /// Deepest average position at which a landing match is judged.
    pub max_weak_position: f64,
    /// Organic landing sessions a page needs before its conversion rate is published.
    pub min_sessions: f64,
    /// Converting sessions (or, for correlations, site goal completions) needed to publish.
    pub min_conversions: f64,
    /// Search clicks a page needs before its daily clicks are correlated with conversions.
    pub min_page_clicks: f64,
    /// Covered days needed for a correlation.
    pub min_correlation_days: usize,
    pub limit: usize,
}

impl Default for LandingThresholds {
    fn default() -> Self {
        Self {
            min_query_impressions: 100.0,
            min_competitor_share: 0.1,
            weak_ctr_ratio: 0.5,
            max_weak_position: 20.0,
            min_sessions: 30.0,
            min_conversions: 5.0,
            min_page_clicks: 20.0,
            min_correlation_days: 14,
            limit: 25,
        }
    }
}

/// Everything [`search_landings`] reads for one site and period.
pub struct LandingInputs<'a> {
    /// Whether Search Console is connected to a property.
    pub connected: bool,
    pub pairs: &'a [QueryPage],
    pub landings: &'a [OrganicLanding],
    /// Search Console clicks per sanitised page URL and day.
    pub page_daily_clicks: &'a [(String, NaiveDate, f64)],
    /// Goal completions per Pacific day, aligned with Search Console.
    pub daily_conversions: &'a BTreeMap<NaiveDate, f64>,
    /// Days Search Console has synced data for.
    pub covered: &'a BTreeSet<NaiveDate>,
}

/// The path a search result lands on, for matching against tracked page views: no query string,
/// fragment or trailing slash. `None` for anything but a credential-free http(s) URL.
pub fn landing_path(page: &str) -> Option<String> {
    let url = Url::parse(page).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    Some(if path.is_empty() {
        "/".into()
    } else {
        path.into()
    })
}

/// The page URL without its query string or fragment, as shown in a report.
fn display_page(page: &str) -> Option<String> {
    landing_path(page)?;
    let mut url = Url::parse(page).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

// SQL groups raw URL text. Host case and default ports can still collapse during URL parsing.
fn canonical_pairs(rows: &[QueryPage]) -> Vec<QueryPage> {
    let mut totals = BTreeMap::new();
    for row in rows {
        let Some(page) = display_page(&row.page) else {
            continue;
        };
        let (clicks, impressions, weighted, ranked) = totals
            .entry((row.query.as_str(), page))
            .or_insert((0.0, 0.0, 0.0, 0.0));
        *clicks += row.clicks;
        *impressions += row.impressions;
        if let Some(position) = row.position {
            *weighted += position * row.ranked_impressions;
            *ranked += row.ranked_impressions;
        }
    }
    totals
        .into_iter()
        .map(
            |((query, page), (clicks, impressions, weighted, ranked))| QueryPage {
                query: query.into(),
                page,
                clicks,
                impressions,
                position: (ranked > 0.0).then(|| weighted / ranked),
                ranked_impressions: ranked,
            },
        )
        .collect()
}

fn query_terms_in_path(query: &str, path: &str) -> bool {
    let path = path.to_lowercase();
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| term.chars().count() >= 3)
        .any(|term| path.contains(term))
}

fn pearson(pairs: &[(f64, f64)]) -> Option<f64> {
    let n = pairs.len() as f64;
    if n < 2.0 || pairs.iter().all(|p| p.0 == pairs[0].0) || pairs.iter().all(|p| p.1 == pairs[0].1)
    {
        return None;
    }
    let (mx, my) = pairs
        .iter()
        .fold((0.0, 0.0), |(x, y), (a, b)| (x + a / n, y + b / n));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    (sxx > 0.0 && syy > 0.0).then(|| sxy / (sxx * syy).sqrt())
}

fn sort_desc(list: &mut [Value], key: impl Fn(&Value) -> f64, name: &str) {
    list.sort_by(|a, b| {
        key(b)
            .total_cmp(&key(a))
            .then_with(|| a[name].as_str().cmp(&b[name].as_str()))
    });
}

fn incremental(value: &Value) -> f64 {
    value["estimate"]["incrementalClicks"]
        .as_f64()
        .unwrap_or(0.0)
}

fn competing_pages(by_query: &HashMap<&str, Vec<&QueryPage>>, t: &LandingThresholds) -> Vec<Value> {
    let mut competing = Vec::new();
    for (query, pages) in by_query {
        let impressions: f64 = pages.iter().map(|page| page.impressions).sum();
        let clicks: f64 = pages.iter().map(|page| page.clicks).sum();
        if impressions < t.min_query_impressions {
            continue;
        }
        let mut rivals: Vec<_> = pages
            .iter()
            .filter(|page| page.impressions / impressions >= t.min_competitor_share)
            .map(|page| (page.page.as_str(), *page))
            .collect();
        if rivals.len() < 2 {
            continue;
        }
        rivals.sort_by(|a, b| {
            b.1.impressions
                .total_cmp(&a.1.impressions)
                .then_with(|| a.0.cmp(b.0))
        });
        let Some((primary, position)) = rivals
            .iter()
            .filter_map(|(url, page)| {
                let position = page.position.filter(|_| page.ranked_impressions > 0.0)?;
                Some((url, position, page.clicks))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)))
            .map(|(url, position, _)| (*url, position))
        else {
            continue;
        };
        let assumed_ctr = expected_ctr(position);
        competing.push(json!({
            "query": query,
            "impressions": impressions,
            "clicks": clicks,
            "primaryPage": primary,
            "pages": rivals.iter().map(|(url, page)| json!({
                "page": url,
                "clicks": page.clicks,
                "impressions": page.impressions,
                "ctr": page.clicks / page.impressions,
                "position": page.position,
                "share": page.impressions / impressions,
            })).collect::<Vec<_>>(),
            "estimate": {
                "incrementalClicks": (impressions * assumed_ctr - clicks).max(0.0),
                "assumedPosition": position,
                "assumedCtr": assumed_ctr,
                "method": "If one page earned every impression of the query at the best competing page's position and the benchmark CTR for that position: impressions × assumed CTR − current clicks.",
            },
        }));
    }
    competing
}

fn weak_landings(pairs: &[QueryPage], t: &LandingThresholds) -> Vec<Value> {
    let mut weak = Vec::new();
    for pair in pairs {
        let Some(position) = pair.position.filter(|_| pair.ranked_impressions > 0.0) else {
            continue;
        };
        if pair.query.is_empty()
            || pair.ranked_impressions < t.min_query_impressions
            || position > t.max_weak_position
        {
            continue;
        }
        let ctr = pair.clicks / pair.impressions;
        let expected = expected_ctr(position);
        if ctr >= expected * t.weak_ctr_ratio {
            continue;
        }
        let Some(path) = landing_path(&pair.page) else {
            continue;
        };
        let terms = query_terms_in_path(&pair.query, &path);
        let mut reasons = vec!["ctrBelowExpected"];
        if !terms {
            reasons.push("queryTermsNotInPath");
        }
        weak.push(json!({
            "query": pair.query,
            "page": pair.page,
            "clicks": pair.clicks,
            "impressions": pair.impressions,
            "ctr": ctr,
            "position": position,
            "expectedCtr": expected,
            "queryTermsInPath": terms,
            "reasons": reasons,
            "estimate": {
                "incrementalClicks": pair.impressions * (expected - ctr),
                "assumedPosition": position,
                "assumedCtr": expected,
                "method": "If a better-matched page earned the benchmark CTR at the current position: impressions × (benchmark CTR − current CTR).",
            },
        }));
    }
    weak
}

/// Competing pages, weak landing matches, high-converting organic landing pages and aggregate
/// correlations for one period.
///
/// Attribution and correlation are kept apart: `valuableLandings` counts only sessions that
/// landed from Organic Search and completed a goal in that same session, while `correlations`
/// compares a page's daily search clicks with the site's daily goal completions and proves no
/// cause. Pages under the session or conversion floors are counted in `suppressed` and never
/// published. Click estimates use the benchmark [`CTR_CURVE`] and state their assumptions.
pub fn search_landings(
    inputs: &LandingInputs,
    from: NaiveDate,
    to: NaiveDate,
    thresholds: &LandingThresholds,
) -> Value {
    let pairs = if inputs.connected {
        canonical_pairs(inputs.pairs)
    } else {
        Vec::new()
    };
    let search_reason = if !inputs.connected {
        Some("notConnected")
    } else if pairs.is_empty() {
        Some("noData")
    } else {
        None
    };

    let mut by_query: HashMap<&str, Vec<&QueryPage>> = HashMap::new();
    for pair in pairs.iter().filter(|pair| !pair.query.is_empty()) {
        by_query.entry(&pair.query).or_default().push(pair);
    }
    let (mut competing, mut weak) = if search_reason.is_none() {
        (
            competing_pages(&by_query, thresholds),
            weak_landings(&pairs, thresholds),
        )
    } else {
        (Vec::new(), Vec::new())
    };

    // Search totals per landing path, for joining with attributable sessions.
    type PathTotals<'a> = (f64, f64, HashMap<&'a str, (f64, f64)>);
    let mut search_by_path: HashMap<String, PathTotals<'_>> = HashMap::new();
    if inputs.connected {
        for pair in &pairs {
            if let Some(path) = landing_path(&pair.page) {
                let entry = search_by_path.entry(path).or_default();
                entry.0 += pair.clicks;
                entry.1 += pair.impressions;
                if !pair.query.is_empty() {
                    let query = entry.2.entry(&pair.query).or_default();
                    query.0 += pair.clicks;
                    query.1 += pair.impressions;
                }
            }
        }
    }

    // Attributable conversions: organic landing sessions that completed a goal in-session.
    let total_sessions: f64 = inputs.landings.iter().map(|l| l.sessions).sum();
    let total_converting: f64 = inputs.landings.iter().map(|l| l.converting_sessions).sum();
    let baseline = (total_sessions >= thresholds.min_sessions
        && total_converting >= thresholds.min_conversions)
        .then(|| total_converting / total_sessions);
    let mut valuable = Vec::new();
    let mut suppressed_landings = 0;
    for landing in inputs.landings {
        if landing.sessions < thresholds.min_sessions
            || landing.converting_sessions < thresholds.min_conversions
        {
            suppressed_landings += 1;
            continue;
        }
        let rate = landing.converting_sessions / landing.sessions;
        let Some(baseline) = baseline.filter(|baseline| rate > *baseline) else {
            continue;
        };
        let search = search_by_path
            .get(&landing.path)
            .filter(|s| s.1 >= thresholds.min_query_impressions);
        let top_queries = search.map(|(_, _, queries)| {
            let mut queries: Vec<_> = queries
                .iter()
                .filter(|(_, totals)| totals.1 >= thresholds.min_query_impressions)
                .map(|(query, (clicks, impressions))| {
                    json!({"query": query, "clicks": clicks, "impressions": impressions})
                })
                .collect();
            sort_desc(
                &mut queries,
                |q| q["clicks"].as_f64().unwrap_or(0.0),
                "query",
            );
            queries.truncate(5);
            queries
        });
        valuable.push(json!({
            "path": landing.path,
            "attribution": "sameSessionGoalCompletion",
            "organicSessions": landing.sessions,
            "convertingSessions": landing.converting_sessions,
            "conversionRate": rate,
            "lift": rate / baseline - 1.0,
            "searchClicks": search.map(|s| s.0),
            "searchImpressions": search.map(|s| s.1),
            "topQueries": top_queries,
        }));
    }

    // Aggregate correlations: daily search clicks to a page against daily site conversions.
    let days: Vec<NaiveDate> = inputs.covered.range(from..=to).copied().collect();
    let total_conversions: f64 = days
        .iter()
        .filter_map(|day| inputs.daily_conversions.get(day))
        .sum();
    let correlation_reason = if !inputs.connected {
        Some("notConnected")
    } else if days.len() < thresholds.min_correlation_days {
        Some("insufficientDays")
    } else if total_conversions < thresholds.min_conversions {
        Some("insufficientConversions")
    } else {
        None
    };
    let mut correlations = Vec::new();
    let mut suppressed_correlations = 0;
    if correlation_reason.is_none() {
        let mut daily: HashMap<String, HashMap<NaiveDate, f64>> = HashMap::new();
        for (page, date, clicks) in inputs.page_daily_clicks {
            if !inputs.covered.contains(date) || !(from..=to).contains(date) {
                continue;
            }
            if let Some(page) = display_page(page) {
                *daily.entry(page).or_default().entry(*date).or_default() += clicks;
            }
        }
        for (page, clicks) in &daily {
            let total: f64 = clicks.values().sum();
            if clicks.len() < thresholds.min_correlation_days || total < thresholds.min_page_clicks
            {
                suppressed_correlations += 1;
                continue;
            }
            let series: Vec<_> = clicks
                .iter()
                .map(|(day, &count)| {
                    (
                        count,
                        inputs.daily_conversions.get(day).copied().unwrap_or(0.0),
                    )
                })
                .collect();
            let goals: f64 = series.iter().map(|pair| pair.1).sum();
            let coefficient = pearson(&series).filter(|_| goals >= thresholds.min_conversions);
            let Some(coefficient) = coefficient else {
                suppressed_correlations += 1;
                continue;
            };
            correlations.push(json!({
                "page": page,
                "kind": "aggregateCorrelation",
                "days": series.len(),
                "searchClicks": total,
                "siteConversions": goals,
                "coefficient": coefficient,
            }));
        }
    }

    sort_desc(&mut competing, incremental, "query");
    sort_desc(&mut weak, incremental, "query");
    sort_desc(
        &mut valuable,
        |v| v["convertingSessions"].as_f64().unwrap_or(0.0),
        "path",
    );
    sort_desc(
        &mut correlations,
        |v| v["coefficient"].as_f64().unwrap_or(0.0),
        "page",
    );
    for list in [&mut competing, &mut weak, &mut valuable, &mut correlations] {
        list.truncate(thresholds.limit);
    }

    json!({
        "from": from,
        "to": to,
        "connected": inputs.connected,
        "thresholds": thresholds,
        "assumptions": {
            "ctrCurve": CTR_CURVE,
            "ctrCurveNote": "Benchmark organic CTR for positions 1–20, linearly interpolated; deeper positions use position 20. It is an industry-style average, not a forecast for this site.",
            "attribution": "A conversion is attributed to an organic landing page only when the session's first page view in the period came from Organic Search, landed on that page, and the same session completed a goal afterwards. Sessions are cookieless.",
            "correlation": "Correlations compare Search Console clicks with site goal completions only on Pacific days Google reported that page. They describe co-movement, not cause, and are never added to attributed conversions.",
        },
        "baselineConversionRate": baseline,
        "checks": {
            "competingPages": check(search_reason),
            "weakLandings": check(search_reason),
            "valuableLandings": check(inputs.landings.is_empty().then_some("noOrganicLandings")),
            "correlations": check(correlation_reason),
        },
        "suppressed": {
            "valuableLandings": suppressed_landings,
            "correlations": suppressed_correlations,
        },
        "competingPages": competing,
        "weakLandings": weak,
        "valuableLandings": valuable,
        "correlations": correlations,
    })
}
