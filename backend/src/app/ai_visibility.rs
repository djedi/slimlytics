//! AI visibility: human referrals from AI assistants, separated from the assistants' search,
//! training and agent crawlers, and compared with traditional search on growth, landing pages,
//! conversions and revenue. Classification lives in `crate::traffic`; this module only queries
//! and aggregates. Everything is attributed per session from its first human page view.
use super::*;
use crate::traffic::{
    ai_crawler_role, crawl_referral_gap, referral_source, CrawlPurpose, SourceKind, AI_PLATFORMS,
};
use std::collections::BTreeMap;

const TOP_PAGES: usize = 5;
const OTHER_AI: &str = "Other AI";

/// Shown with every report so nobody reads crawls or referrals as proof of citation.
const LIMITS: &[&str] = &[
    "Neither a crawl nor a referral proves a citation. Hosts, campaign tags and crawler identities are signals, not verified sources. Only recorded events are visible.",
    "Agent fetches (ChatGPT-User, Claude-User, Perplexity-User) are live requests on behalf of a user and are the closest signal to a citation, but answers can still omit the link.",
    "Gemini and Copilot ground answers with Googlebot and Bingbot, which cannot be told apart from traditional search crawling; their AI crawl counts are therefore incomplete. Google-Extended is mostly a robots.txt token and rarely appears in requests.",
    "Assistant apps and privacy settings often strip the referrer. Those visits land as Direct; direct sessions landing on deep pages are shown as possible lost referrers, not attributed.",
    "Shared AI crawlers are unattributed. Unidentified crawlers may go undetected.",
    "Conversions and revenue use the session's first page view (first touch within the session); earlier visits from other sources are not credited.",
];

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/sites/{site_id}/ai-visibility", get(ai_visibility))
}

#[derive(Deserialize)]
struct VisibilityQuery {
    from: NaiveDate,
    to: NaiveDate,
}

#[derive(Default, Clone)]
struct Totals {
    sessions: i64,
    prior_sessions: i64,
    page_views: i64,
    conversions: i64,
    converted_sessions: i64,
    revenue: f64,
    tagged_without_referrer: i64,
    pages: BTreeMap<String, (i64, i64, f64)>,
}

impl Totals {
    fn json(&self) -> Value {
        json!({
            "sessions": self.sessions,
            "priorSessions": self.prior_sessions,
            "growth": growth(self.sessions, self.prior_sessions),
            "pageViews": self.page_views,
            "conversions": self.conversions,
            "conversionRate": rate(self.converted_sessions, self.sessions),
            "revenue": round(self.revenue),
            "taggedWithoutReferrer": self.tagged_without_referrer,
        })
    }
    fn top_pages(&self) -> Value {
        let mut pages: Vec<_> = self.pages.iter().collect();
        pages.sort_by(|a, b| {
            (b.1 .0, b.1 .1)
                .cmp(&(a.1 .0, a.1 .1))
                .then_with(|| a.0.cmp(b.0))
        });
        Value::Array(
            pages
                .into_iter()
                .take(TOP_PAGES)
                .map(|(path, (sessions, conversions, revenue))| {
                    json!({"path": path, "sessions": sessions, "conversions": conversions, "revenue": round(*revenue)})
                })
                .collect(),
        )
    }
}

fn growth(current: i64, prior: i64) -> Option<f64> {
    (prior > 0).then(|| round((current - prior) as f64 / prior as f64))
}
fn rate(n: i64, d: i64) -> Option<f64> {
    (d > 0).then(|| round(n as f64 / d as f64))
}
fn round(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

#[derive(Default)]
struct Crawls {
    search: i64,
    training: i64,
    agent: i64,
    prior: i64,
    pages: BTreeMap<String, i64>,
}

type SessionRow = (
    bool,
    Option<String>,
    Option<String>,
    String,
    i64,
    i64,
    i64,
    i64,
    f64,
    bool,
);

async fn ai_visibility(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<VisibilityQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    Ok(Json(visibility_value(&s, site, q.from, q.to).await?))
}

/// The AI visibility report for a site the caller has already been authorized for.
pub(super) async fn visibility_value(
    s: &AppState,
    site: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Value, ApiError> {
    let q = VisibilityQuery { from, to };
    let ((start, end, prior), zone) = bounds(&s.pool, site, q.from, q.to).await?;
    let prior_from = q
        .from
        .checked_sub_signed(q.to - q.from + chrono::Duration::days(1))
        .ok_or_else(|| ApiError::BadRequest("invalid date range".into()))?;
    let prior_to = q
        .from
        .pred_opt()
        .ok_or_else(|| ApiError::BadRequest("invalid date range".into()))?;
    let (_, _, lookback) = date_bounds(prior_from, prior_to, &zone)
        .map_err(|message| ApiError::BadRequest(message.into()))?;

    // Periods 0 and 1 use identical rules. Period -1 supplies only fallback landings.
    let sessions_fut = sqlx::query_as::<_, SessionRow>(
        "WITH first AS (
           SELECT DISTINCT ON (session_id, bucket) session_id, bucket, host, src, path FROM (
             SELECT session_id, CASE WHEN occurred_at >= $2 THEN 1 WHEN occurred_at >= $4 THEN 0 ELSE -1 END bucket,
               referrer_host host, utm_source src, path, occurred_at, id
             FROM events WHERE site_id=$1 AND occurred_at >= $5 AND occurred_at < $3
               AND traffic_class='human' AND event_name='pageview') landings
           ORDER BY session_id, bucket, occurred_at, id),
         pv AS (
           SELECT session_id, (occurred_at >= $2)::int bucket,
             count(*) FILTER (WHERE event_name='pageview') n, sum(revenue_amount) r,
             bool_or(revenue_amount IS NOT NULL AND nullif(trim(revenue_currency),'') IS NULL) missing
           FROM events WHERE site_id=$1 AND occurred_at >= $4 AND occurred_at < $3
             AND traffic_class='human' GROUP BY 1,2),
         conv AS (
           SELECT e.session_id, (gc.occurred_at >= $2)::int bucket, count(*) n
           FROM goal_completions gc JOIN events e ON e.id=gc.event_id
           WHERE gc.site_id=$1 AND e.site_id=$1 AND gc.occurred_at >= $4 AND gc.occurred_at < $3
             AND e.traffic_class='human' GROUP BY 1,2)
         SELECT pv.bucket=1, f.host, f.src, f.path, count(*)::bigint,
           sum(pv.n)::bigint, COALESCE(sum(conv.n),0)::bigint,
           count(conv.n), COALESCE(sum(pv.r),0)::float8, bool_or(pv.missing)
         FROM pv LEFT JOIN conv USING(session_id,bucket)
         JOIN first f ON f.session_id=pv.session_id AND f.bucket=pv.bucket-(pv.n=0)::int
         WHERE pv.n>0 OR pv.r IS NOT NULL OR conv.n IS NOT NULL
         GROUP BY 1,2,3,4",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .bind(prior)
    .bind(lookback)
    .fetch_all(&s.pool);
    let crawls_fut = sqlx::query_as::<_, (bool, String, String, String, i64)>(
        "SELECT occurred_at >= $2, COALESCE(automation_name,'unknown'), automation_category, path,
           count(*)::bigint
         FROM events WHERE site_id=$1 AND occurred_at >= $4 AND occurred_at < $3
           AND event_name='pageview' AND traffic_class <> 'human'
           AND automation_category IN ('ai-crawler','crawler')
         GROUP BY 1,2,3,4",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .bind(prior)
    .fetch_all(&s.pool);
    let currencies_fut = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT upper(revenue_currency) FROM events
         WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
           AND traffic_class='human' AND revenue_amount IS NOT NULL
           AND nullif(trim(revenue_currency),'') IS NOT NULL ORDER BY 1",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .fetch_all(&s.pool);
    let (sessions, crawl_rows, currencies) =
        tokio::try_join!(sessions_fut, crawls_fut, currencies_fut)?;

    let mut platforms: BTreeMap<&str, Totals> = BTreeMap::new();
    let mut engines: BTreeMap<&str, Totals> = BTreeMap::new();
    let mut kinds: BTreeMap<&str, Totals> = BTreeMap::new();
    let (mut direct_deep, mut direct_total) = (0i64, 0i64);
    let mut unknown_currency = false;
    for (cur, host, src, path, n, views, conversions, converted, revenue, missing) in sessions {
        unknown_currency |= cur && missing;
        let source = referral_source(host.as_deref(), src.as_deref());
        let mut targets: Vec<&mut Totals> = Vec::with_capacity(2);
        let kind = kinds.entry(source.kind.as_str()).or_default();
        targets.push(kind);
        match source.kind {
            SourceKind::Ai => targets.push(platforms.entry(source.name).or_default()),
            SourceKind::Search => targets.push(engines.entry(source.name).or_default()),
            _ => {}
        }
        for t in targets {
            if !cur {
                t.prior_sessions += n;
                continue;
            }
            t.sessions += n;
            t.page_views += views;
            t.conversions += conversions;
            t.converted_sessions += converted;
            t.revenue += revenue;
            if source.kind == SourceKind::Ai && host.as_deref().is_none_or(str::is_empty) {
                t.tagged_without_referrer += n;
            }
            let page = t.pages.entry(path.clone()).or_default();
            page.0 += n;
            page.1 += conversions;
            page.2 += revenue;
        }
        if cur && source.kind == SourceKind::Direct {
            direct_total += n;
            if path != "/" {
                direct_deep += n;
            }
        }
    }

    let mut ai_crawls: BTreeMap<&str, Crawls> = BTreeMap::new();
    let mut unattributed: BTreeMap<String, i64> = BTreeMap::new();
    let mut search_crawls: BTreeMap<&str, i64> = BTreeMap::new();
    for (cur, name, category, path, n) in crawl_rows {
        if category == "crawler" {
            let engine = match name.as_str() {
                "Googlebot" => "Google",
                "Bingbot" => "Bing",
                "DuckDuckBot" => "DuckDuckGo",
                "YandexBot" => "Yandex",
                "Baiduspider" => "Baidu",
                _ => continue,
            };
            if cur {
                *search_crawls.entry(engine).or_default() += n;
            }
            continue;
        }
        let Some(role) = ai_crawler_role(&name) else {
            if cur {
                *unattributed.entry(name).or_default() += n;
            }
            continue;
        };
        let c = ai_crawls.entry(role.platform).or_default();
        if !cur {
            c.prior += n;
            continue;
        }
        match role.purpose {
            CrawlPurpose::Search => c.search += n,
            CrawlPurpose::Training => c.training += n,
            CrawlPurpose::Agent => c.agent += n,
        }
        *c.pages.entry(path).or_default() += n;
    }

    let empty = Totals::default();
    let no_crawls = Crawls::default();
    let platform_rows: Vec<Value> = AI_PLATFORMS
        .iter()
        .copied()
        .chain([OTHER_AI])
        .map(|name| {
            let r = platforms.get(name).unwrap_or(&empty);
            let c = ai_crawls.get(name).unwrap_or(&no_crawls);
            let total = c.search + c.training + c.agent;
            let mut crawled: Vec<_> = c.pages.iter().collect();
            crawled.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            json!({
                "platform": name,
                "referrals": r.json(),
                "crawls": {
                    "search": c.search, "training": c.training, "agent": c.agent,
                    "total": total, "prior": c.prior,
                    "attributable": !matches!(name, OTHER_AI | "Copilot" | "Gemini") || total > 0,
                },
                "referralsPerThousandCrawls": (total > 0)
                    .then(|| round(r.sessions as f64 * 1000.0 / total as f64)),
                "frequentCrawlsFewReferrals": crawl_referral_gap(total, r.sessions),
                "topPages": r.top_pages(),
                "crawledPages": crawled.into_iter().take(TOP_PAGES)
                    .map(|(path, n)| json!({"path": path, "crawls": n}))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();

    let mut search_rows: Vec<(&str, &Totals)> = engines.iter().map(|(k, v)| (*k, v)).collect();
    search_rows.sort_by(|a, b| b.1.sessions.cmp(&a.1.sessions).then(a.0.cmp(b.0)));
    let search: Vec<Value> = search_rows
        .into_iter()
        .map(|(name, t)| {
            let mut v = t.json();
            v["name"] = json!(name);
            v["topPages"] = t.top_pages();
            v
        })
        .collect();

    let sources: Vec<Value> = ["ai", "search", "direct", "other"]
        .into_iter()
        .map(|k| {
            let t = kinds.get(k).unwrap_or(&empty);
            let mut v = t.json();
            v["kind"] = json!(k);
            v["topPages"] = t.top_pages();
            v
        })
        .collect();

    let mut unattributed: Vec<_> = unattributed.into_iter().collect();
    unattributed.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut limits: Vec<&str> = LIMITS.to_vec();
    if currencies.len() > 1 {
        limits.push("Revenue is summed across currencies without conversion.");
    }

    Ok(json!({
        "from": q.from,
        "to": q.to,
        "platforms": platform_rows,
        "search": search,
        "searchCrawls": search_crawls,
        "sources": sources,
        "revenueCurrencies": currencies,
        "hasUnknownCurrency": unknown_currency,
        "unknowns": {
            "unattributedAiCrawls": unattributed.into_iter()
                .map(|(name, crawls)| json!({"name": name, "crawls": crawls}))
                .collect::<Vec<_>>(),
            "otherAiReferralSessions": platforms.get(OTHER_AI).map_or(0, |t| t.sessions),
            "directSessions": direct_total,
            "directDeepLinkSessions": direct_deep,
            "otherReferralSessions": kinds.get("other").map_or(0, |t| t.sessions),
        },
        "thresholds": {
            "minCrawls": crate::traffic::CRAWL_GAP_MIN_CRAWLS,
            "crawlsPerReferral": crate::traffic::CRAWL_GAP_RATIO,
        },
        "limits": limits,
    }))
}
