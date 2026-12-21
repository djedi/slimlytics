//! Turns SEO findings (`seo_opportunities` and `search_landings` reports) into persisted,
//! deduplicated tasks with a recommended action, and compares a subject's search metrics before
//! and after a task was completed.
//!
//! Comparisons are observational. They describe what the engine reported around the completion
//! date; demand, seasonality, ranking updates and other site changes move the same numbers, so no
//! result here claims that the action caused a change.

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{json, Value};

use crate::search_console::expected_ctr;

/// Which kind of finding a task came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    QuickWin,
    RisingQuery,
    DecayingPage,
    InactivePage,
    CompetingPages,
    WeakLanding,
}

impl TaskKind {
    pub const ALL: [TaskKind; 6] = [
        TaskKind::QuickWin,
        TaskKind::RisingQuery,
        TaskKind::DecayingPage,
        TaskKind::InactivePage,
        TaskKind::CompetingPages,
        TaskKind::WeakLanding,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskKind::QuickWin => "quickWin",
            TaskKind::RisingQuery => "risingQuery",
            TaskKind::DecayingPage => "decayingPage",
            TaskKind::InactivePage => "inactivePage",
            TaskKind::CompetingPages => "competingPages",
            TaskKind::WeakLanding => "weakLanding",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// Whether the task's subject is a page URL (otherwise a search query).
    pub fn subject_is_page(self) -> bool {
        matches!(self, TaskKind::DecayingPage | TaskKind::InactivePage)
    }

    /// What to do about the finding. Worded as work to try, never as a promised outcome.
    pub fn recommended_action(self) -> &'static str {
        match self {
            TaskKind::QuickWin => "Rewrite the title and meta description of the ranking page to match this query more closely, and check the snippet shown in results.",
            TaskKind::RisingQuery => "Review whether a page answers this query well; expand or create content for it and link to it internally.",
            TaskKind::DecayingPage => "Review and refresh the page: update outdated content, check for competing or replaced pages, and confirm it is still indexed and linked internally.",
            TaskKind::InactivePage => "Check whether the page still exists, is indexable and is not redirected or blocked; restore or redirect it if it was removed by mistake.",
            TaskKind::CompetingPages => "Pick one primary page for this query; consolidate, differentiate or canonicalise the competing pages and point internal links at the primary one.",
            TaskKind::WeakLanding => "Check whether a better-matched page exists for this query; improve this page's relevance or link searchers to the better page.",
        }
    }
}

/// A finding ready to be stored as a task.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskCandidate {
    pub source: String,
    pub kind: TaskKind,
    /// The query or page the task is about.
    pub subject: String,
    /// Benchmark-based estimate of clicks at stake, used to rank tasks. Not a forecast.
    pub potential_clicks: f64,
    pub recommended_action: String,
    pub supporting_queries: Vec<String>,
    pub supporting_pages: Vec<String>,
    /// The finding as reported, kept with the task's history.
    pub evidence: Value,
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value[key].as_f64().filter(|value| value.is_finite())
}

fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

/// Builds task candidates from a `seo-opportunities` report and, when available, a
/// `search-landings` report (Google only). Findings missing their subject are skipped. Candidates
/// are ranked by potential clicks, then kind and subject for a stable order.
pub fn task_candidates(opportunities: &Value, landings: Option<&Value>) -> Vec<TaskCandidate> {
    let mut tasks = Vec::new();
    let mut push = |source: &str,
                    kind: TaskKind,
                    subject: Option<String>,
                    potential: f64,
                    queries: Vec<String>,
                    pages: Vec<String>,
                    evidence: &Value| {
        let Some(subject) = subject else { return };
        tasks.push(TaskCandidate {
            source: source.to_owned(),
            kind,
            subject,
            potential_clicks: if potential.is_finite() {
                potential.max(0.0)
            } else {
                0.0
            },
            recommended_action: kind.recommended_action().to_owned(),
            supporting_queries: queries,
            supporting_pages: pages,
            evidence: evidence.clone(),
        });
    };

    for report in items(opportunities, "sources") {
        let Some(source) = text(report, "source") else {
            continue;
        };
        let covered = report["coverage"]["current"]["coveredDays"]
            .as_f64()
            .unwrap_or(0.0);
        for item in items(report, "quickWins") {
            let query = text(item, "query");
            push(
                &source,
                TaskKind::QuickWin,
                query.clone(),
                number(item, "potentialClicks").unwrap_or(0.0),
                query.into_iter().collect(),
                vec![],
                item,
            );
        }
        for item in items(report, "risingQueries") {
            let query = text(item, "query");
            let potential = match (number(item, "impressions"), number(item, "position")) {
                (Some(impressions), Some(position)) => {
                    impressions * expected_ctr(position) - number(item, "clicks").unwrap_or(0.0)
                }
                _ => 0.0,
            };
            push(
                &source,
                TaskKind::RisingQuery,
                query.clone(),
                potential,
                query.into_iter().collect(),
                vec![],
                item,
            );
        }
        for item in items(report, "decayingPages") {
            let page = text(item, "page");
            push(
                &source,
                TaskKind::DecayingPage,
                page.clone(),
                number(item, "lostClicksPerDay").unwrap_or(0.0) * covered,
                vec![],
                page.into_iter().collect(),
                item,
            );
        }
        for item in items(report, "inactivePages") {
            let page = text(item, "page");
            push(
                &source,
                TaskKind::InactivePage,
                page.clone(),
                number(item, "previousClicks").unwrap_or(0.0),
                vec![],
                page.into_iter().collect(),
                item,
            );
        }
    }
    if let Some(landings) = landings {
        for item in items(landings, "competingPages") {
            let query = text(item, "query");
            let pages = items(item, "pages")
                .filter_map(|page| text(page, "page"))
                .collect();
            push(
                "google",
                TaskKind::CompetingPages,
                query.clone(),
                number(&item["estimate"], "incrementalClicks").unwrap_or(0.0),
                query.into_iter().collect(),
                pages,
                item,
            );
        }
        for item in items(landings, "weakLandings") {
            let query = text(item, "query");
            let page = text(item, "page");
            // One task per query–page pair.
            let subject = query
                .as_ref()
                .zip(page.as_ref())
                .map(|(q, p)| format!("{q} → {p}"));
            push(
                "google",
                TaskKind::WeakLanding,
                subject,
                number(&item["estimate"], "incrementalClicks").unwrap_or(0.0),
                query.into_iter().collect(),
                page.into_iter().collect(),
                item,
            );
        }
    }
    tasks.sort_by(|a, b| {
        b.potential_clicks
            .total_cmp(&a.potential_clicks)
            .then_with(|| a.kind.as_str().cmp(b.kind.as_str()))
            .then_with(|| a.subject.cmp(&b.subject))
    });
    let mut seen = std::collections::HashSet::new();
    tasks.retain(|task| seen.insert(dedupe_key(&task.source, task.kind, &task.subject)));
    tasks
}

/// Fold query and host case, but never fold a URL path.
pub fn dedupe_key(source: &str, kind: TaskKind, subject: &str) -> String {
    let query = |q: &str| {
        q.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let page = |p: &str| {
        url::Url::parse(p.trim())
            .map(|url| url.as_str().trim_end_matches('/').to_owned())
            .unwrap_or_else(|_| p.trim().to_owned())
    };
    let normal = match kind {
        TaskKind::WeakLanding => subject
            .rsplit_once(" → ")
            .map(|(q, p)| format!("{} → {}", query(q), page(p)))
            .unwrap_or_else(|| subject.to_owned()),
        k if k.subject_is_page() => page(subject),
        _ => query(subject),
    };
    // Bound btree keys even for long URLs.
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use sha2::{Digest, Sha256};
    let digest = STANDARD.encode(Sha256::digest(normal));
    format!("{source}:{}:{digest}", kind.as_str())
}

/// The status to show: a snooze ends on its `snoozed_until` date.
pub fn effective_status(
    status: &str,
    snoozed_until: Option<NaiveDate>,
    today: NaiveDate,
) -> &'static str {
    match status {
        "snoozed" if snoozed_until.is_some_and(|until| until > today) => "snoozed",
        "snoozed" | "open" => "open",
        "dismissed" => "dismissed",
        "completed" => "completed",
        _ => "open",
    }
}

/// Days measured on each side of a completion date.
pub const FOLLOW_UP_DAYS: i64 = 28;
/// Share of the window that must have synced data before a side is compared.
pub const FOLLOW_UP_MIN_COVERAGE: f64 = 0.8;

/// One subject's search totals over a window of synced data.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectWindow {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub days: usize,
    pub covered_days: usize,
    pub clicks: f64,
    pub impressions: f64,
    pub position: Option<f64>,
}

impl SubjectWindow {
    fn covered(&self) -> bool {
        self.days > 0 && self.covered_days as f64 / self.days as f64 >= FOLLOW_UP_MIN_COVERAGE
    }

    fn summary(&self) -> Value {
        let per_day =
            |total: f64| (self.covered_days > 0).then(|| total / self.covered_days as f64);
        json!({
            "from": self.from,
            "to": self.to,
            "days": self.days,
            "coveredDays": self.covered_days,
            "clicks": (self.covered_days > 0).then_some(self.clicks),
            "impressions": (self.covered_days > 0).then_some(self.impressions),
            "clicksPerDay": per_day(self.clicks),
            "impressionsPerDay": per_day(self.impressions),
            "ctr": (self.impressions > 0.0).then(|| self.clicks / self.impressions),
            "position": self.position,
        })
    }
}

/// Compares a subject's per-covered-day search metrics in the window before completion with the
/// window after it. `status` is `measured`, `pending` (the after window is not yet
/// [`FOLLOW_UP_DAYS`] long and well covered) or `insufficientData` (missing observations).
pub fn follow_up(before: &SubjectWindow, after: &SubjectWindow) -> Value {
    let status =
        if !before.covered() || (after.days as i64 >= FOLLOW_UP_DAYS && after.covered_days == 0) {
            "insufficientData"
        } else if (after.days as i64) < FOLLOW_UP_DAYS || !after.covered() {
            "pending"
        } else {
            "measured"
        };
    let change = (status == "measured").then(|| {
        let b = before.clicks / before.covered_days as f64;
        let a = after.clicks / after.covered_days as f64;
        let bi = before.impressions / before.covered_days as f64;
        let ai = after.impressions / after.covered_days as f64;
        json!({
            "clicksPerDay": a - b,
            "clicksPerDayRatio": (b > 0.0).then(|| a / b - 1.0),
            "impressionsPerDay": ai - bi,
            "position": after.position.zip(before.position).map(|(a, b)| a - b),
        })
    });
    json!({
        "status": status,
        "windowDays": FOLLOW_UP_DAYS,
        "minCoverage": FOLLOW_UP_MIN_COVERAGE,
        "before": before.summary(),
        "after": after.summary(),
        "change": change,
        "interpretation": "observational",
        "note": "Before/after comparison of what the search engine reported. Search demand, seasonality, ranking updates and other changes affect these numbers too, so this does not show that the action was the cause.",
    })
}
