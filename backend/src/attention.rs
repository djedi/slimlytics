//! "Needs attention" across every site a user can see: turns per-site measurements into ranked,
//! explained findings (tracking outages, unusual traffic, new referrals, declining organic
//! pages, device conversion drops and AI referral changes).
//!
//! Everything here is pure: callers measure, this module decides what is worth a human's time.
//! Every comparative signal needs both enough volume and a change that is unlikely to be
//! chance, so small sites and quiet pages do not produce noise.
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    TrackingOutage,
    UnusualTraffic,
    NewReferral,
    OrganicDecline,
    DeviceConversionDrop,
    AiReferralChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Low,
    Medium,
    High,
}

/// The dashboard panel a finding links to, with the subject it is about.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub view: &'static str,
    pub days: i64,
    /// The report dimension and value the finding is about, for example `referrer` and a host.
    pub filter: Option<(String, String)>,
}

/// A finding before it is attached to a site.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub kind: Kind,
    pub severity: Severity,
    /// Ordering weight: severity first, then how unlikely the change is to be chance.
    pub score: f64,
    /// Visitors (or conversions, or expected events for an outage) at stake.
    pub opportunity: f64,
    pub title: String,
    pub evidence: Value,
    pub recommendation: String,
    pub link: Link,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// Site-wide visitors needed in the larger period before traffic changes are judged.
    pub min_site_visitors: f64,
    /// Visitors needed in the larger period for a page, source or segment change.
    pub min_segment_visitors: f64,
    /// Relative change that is worth reporting (0.4 = 40%).
    pub min_relative_change: f64,
    /// Poisson z-score a count change must exceed.
    pub min_z: f64,
    /// Visitors a referrer must bring in the current period to be a notable new referral.
    pub min_new_referral_visitors: f64,
    /// Sessions per period, and conversions in the earlier period, to judge a conversion rate.
    pub min_device_sessions: f64,
    pub min_device_conversions: f64,
}

pub const DEFAULT_THRESHOLDS: Thresholds = Thresholds {
    min_site_visitors: 50.0,
    min_segment_visitors: 20.0,
    min_relative_change: 0.4,
    min_z: 3.0,
    min_new_referral_visitors: 10.0,
    min_device_sessions: 50.0,
    min_device_conversions: 5.0,
};

/// Findings of one kind per site that are kept, so one site cannot flood the list.
pub const MAX_PER_KIND: usize = 3;

fn severity_weight(severity: Severity) -> f64 {
    match severity {
        Severity::High => 300.0,
        Severity::Medium => 200.0,
        Severity::Low => 100.0,
    }
}

fn score(severity: Severity, z: f64) -> f64 {
    severity_weight(severity) + z.abs().min(99.0)
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Change of two Poisson counts in standard deviations (0 when both are zero).
pub fn count_z(current: f64, previous: f64) -> f64 {
    let total = current + previous;
    if total <= 0.0 {
        0.0
    } else {
        (current - previous) / total.sqrt()
    }
}

/// Relative change, or `None` without a baseline.
pub fn relative_change(current: f64, previous: f64) -> Option<f64> {
    (previous > 0.0).then(|| (current - previous) / previous)
}

/// Whether a count change is both large enough and unlikely to be noise.
fn notable(current: f64, previous: f64, min_volume: f64, t: &Thresholds) -> Option<(f64, f64)> {
    if current.max(previous) < min_volume {
        return None;
    }
    let change = relative_change(current, previous)?;
    let z = count_z(current, previous);
    (change.abs() >= t.min_relative_change && z.abs() >= t.min_z).then_some((change, z))
}

fn percent(change: f64) -> String {
    format!("{:+.0}%", change * 100.0)
}

/// Collection health as already assessed by the tracking-health checks.
pub struct OutageInput<'a> {
    /// `outage`, `delayed`, `quiet`, `healthy` or `noData`.
    pub state: &'a str,
    pub silent_minutes: Option<i64>,
    pub expected_events: Option<f64>,
    pub summary: &'a str,
    pub remedy: Option<&'a str>,
}

pub fn outage_finding(input: &OutageInput<'_>, days: i64) -> Option<Draft> {
    let severity = match input.state {
        "outage" => Severity::High,
        "delayed" => Severity::Medium,
        _ => return None,
    };
    let expected = input.expected_events.unwrap_or(0.0);
    Some(Draft {
        kind: Kind::TrackingOutage,
        severity,
        score: score(severity, expected.sqrt()),
        opportunity: round1(expected),
        title: if severity == Severity::High {
            "Tracking appears to be down".into()
        } else {
            "Tracking is delayed".into()
        },
        evidence: json!({
            "summary": input.summary,
            "silentMinutes": input.silent_minutes,
            "expectedEvents": input.expected_events.map(round1),
        }),
        recommendation: input.remedy.map_or_else(
            || "Run the installation check in Settings and confirm the tracking snippet is still on every page.".into(),
            str::to_owned,
        ),
        link: Link {
            view: "settings",
            days,
            filter: None,
        },
    })
}

pub fn traffic_finding(current: f64, previous: f64, days: i64, t: &Thresholds) -> Option<Draft> {
    let (change, z) = notable(current, previous, t.min_site_visitors, t)?;
    let drop = change < 0.0;
    let severity = if drop && change <= -0.5 {
        Severity::High
    } else {
        Severity::Medium
    };
    Some(Draft {
        kind: Kind::UnusualTraffic,
        severity,
        score: score(severity, z),
        opportunity: (current - previous).abs(),
        title: format!(
            "Visitors {} {}",
            if drop { "fell" } else { "rose" },
            percent(change)
        ),
        evidence: json!({"current": current, "previous": previous, "change": round1(change * 100.0)}),
        recommendation: if drop {
            "Compare channels and top pages with the previous period to find where visitors were lost; check for a broken page, a lost ranking or a campaign that ended.".into()
        } else {
            "Check referrers and campaigns to see what drove the spike, and switch to All traffic to rule out bots.".into()
        },
        link: Link {
            view: "overview",
            days,
            filter: None,
        },
    })
}

pub fn ai_finding(current: f64, previous: f64, days: i64, t: &Thresholds) -> Option<Draft> {
    let (change, z) = notable(current, previous, t.min_segment_visitors, t)?;
    let drop = change < 0.0;
    let severity = if drop {
        Severity::Medium
    } else {
        Severity::Low
    };
    Some(Draft {
        kind: Kind::AiReferralChange,
        severity,
        score: score(severity, z),
        opportunity: (current - previous).abs(),
        title: format!(
            "AI assistant referrals {} {}",
            if drop { "fell" } else { "rose" },
            percent(change)
        ),
        evidence: json!({"current": current, "previous": previous, "change": round1(change * 100.0)}),
        recommendation: if drop {
            "Review which pages AI assistants used to cite and keep them accurate, current and crawlable.".into()
        } else {
            "See which pages AI assistants send visitors to and make sure they lead somewhere useful.".into()
        },
        link: Link {
            view: "referrers",
            days,
            filter: Some(("channel".into(), "AI Assistants".into())),
        },
    })
}

/// Organic Search visitors per landing page: `(path, current, previous)`.
pub fn organic_findings(
    rows: &[(String, f64, f64)],
    days: i64,
    t: &Thresholds,
    sort: Sort,
) -> Vec<Draft> {
    let mut found: Vec<Draft> = rows
        .iter()
        .filter_map(|(path, current, previous)| {
            let (change, z) = notable(*current, *previous, t.min_segment_visitors, t)?;
            (change < 0.0).then(|| {
                let severity = if change <= -0.6 {
                    Severity::High
                } else {
                    Severity::Medium
                };
                Draft {
                    kind: Kind::OrganicDecline,
                    severity,
                    score: score(severity, z),
                    opportunity: previous - current,
                    title: format!("Organic visitors to {path} fell {}", percent(change)),
                    evidence: json!({"path": path, "current": current, "previous": previous, "change": round1(change * 100.0)}),
                    recommendation: "Check the page still ranks for its main queries, refresh outdated content and confirm it is indexable.".into(),
                    link: Link { view: "pages", days, filter: Some(("page".into(), path.clone())) },
                }
            })
        })
        .collect();
    keep_top(&mut found, sort);
    found
}

/// Visitors per referring host: `(host, current, previous)`.
pub fn referral_findings(
    rows: &[(String, f64, f64)],
    days: i64,
    t: &Thresholds,
    sort: Sort,
) -> Vec<Draft> {
    let mut found: Vec<Draft> = rows
        .iter()
        .filter(|(_, current, earlier)| *earlier == 0.0 && *current >= t.min_new_referral_visitors)
        .map(|(host, current, _)| Draft {
            kind: Kind::NewReferral,
            severity: Severity::Low,
            score: score(Severity::Low, current.sqrt()),
            opportunity: *current,
            title: format!("New referral from {host}"),
            evidence: json!({"host": host, "current": current, "previous": 0}),
            recommendation: "See which page links to you and what it says; thank the author, keep the linked page current and consider a follow-up.".into(),
            link: Link { view: "referrers", days, filter: Some(("referrer".into(), host.clone())) },
        })
        .collect();
    keep_top(&mut found, sort);
    found
}

/// Sessions and converting sessions per device: `(device, sessions, converted, previous
/// sessions, previously converted)`.
pub type DeviceRow = (String, f64, f64, f64, f64);

pub fn device_findings(rows: &[DeviceRow], days: i64, t: &Thresholds, sort: Sort) -> Vec<Draft> {
    let mut found: Vec<Draft> = rows
        .iter()
        .filter_map(|(device, sessions, converted, prev_sessions, prev_converted)| {
            if *sessions < t.min_device_sessions
                || *prev_sessions < t.min_device_sessions
                || *prev_converted < t.min_device_conversions
            {
                return None;
            }
            let rate = converted / sessions;
            let prev_rate = prev_converted / prev_sessions;
            let change = relative_change(rate, prev_rate)?;
            // Two-proportion z-test with a pooled rate.
            let pooled = (converted + prev_converted) / (sessions + prev_sessions);
            let se = (pooled * (1.0 - pooled) * (1.0 / sessions + 1.0 / prev_sessions)).sqrt();
            let z = if se > 0.0 { (rate - prev_rate) / se } else { 0.0 };
            if change > -t.min_relative_change || z > -t.min_z.min(2.5) {
                return None;
            }
            let severity = Severity::High;
            Some(Draft {
                kind: Kind::DeviceConversionDrop,
                severity,
                score: score(severity, z),
                // Conversions lost at the earlier rate.
                opportunity: round1(prev_rate * sessions - converted),
                title: format!("{} conversion rate fell {}", capitalize(device), percent(change)),
                evidence: json!({
                    "device": device,
                    "sessions": sessions, "conversions": converted, "rate": round1(rate * 100.0),
                    "previousSessions": prev_sessions, "previousConversions": prev_converted,
                    "previousRate": round1(prev_rate * 100.0),
                }),
                recommendation: format!("Test the checkout and signup flows on {device}: look for layout, form or payment problems introduced recently."),
                link: Link { view: "devices", days, filter: Some(("device".into(), device.clone())) },
            })
        })
        .collect();
    keep_top(&mut found, sort);
    found
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub(crate) fn keep_top(found: &mut Vec<Draft>, sort: Sort) {
    rank(found, sort, |d| d, |d| d.title.clone());
    found.truncate(MAX_PER_KIND);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Priority,
    Opportunity,
}

impl Sort {
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("priority") => Some(Self::Priority),
            Some("opportunity") => Some(Self::Opportunity),
            _ => None,
        }
    }
}

/// Orders findings; `key` breaks ties deterministically (for example site name then title).
pub fn rank<T>(
    items: &mut [T],
    sort: Sort,
    draft: impl Fn(&T) -> &Draft,
    key: impl Fn(&T) -> String,
) {
    items.sort_by(|a, b| {
        let (da, db) = (draft(a), draft(b));
        let primary = match sort {
            Sort::Priority => db.score.total_cmp(&da.score),
            Sort::Opportunity => db
                .opportunity
                .total_cmp(&da.opportunity)
                .then(db.score.total_cmp(&da.score)),
        };
        primary.then_with(|| key(a).cmp(&key(b)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: Thresholds = DEFAULT_THRESHOLDS;

    #[test]
    fn traffic_drop_is_reported_with_evidence_and_link() {
        let found = traffic_finding(100.0, 300.0, 7, &T).expect("a real drop");
        assert_eq!(found.kind, Kind::UnusualTraffic);
        assert_eq!(found.severity, Severity::High);
        assert_eq!(found.opportunity, 200.0);
        assert_eq!(found.title, "Visitors fell -67%");
        assert_eq!(found.evidence["previous"], 300.0);
        assert_eq!(found.link.view, "overview");
        assert_eq!(found.link.days, 7);
    }

    #[test]
    fn low_volume_and_small_changes_are_noise() {
        // 3 → 12 visitors is +300% but far below the volume floor.
        assert!(traffic_finding(12.0, 3.0, 7, &T).is_none());
        // Plenty of volume, but only a 10% change.
        assert!(traffic_finding(1100.0, 1000.0, 7, &T).is_none());
        // Without a baseline there is nothing to compare.
        assert!(traffic_finding(500.0, 0.0, 7, &T).is_none());
        assert!(ai_finding(9.0, 2.0, 7, &T).is_none());
        assert!(organic_findings(&[("/a".into(), 2.0, 15.0)], 7, &T, Sort::Priority).is_empty());
        assert!(
            referral_findings(&[("x.example".into(), 4.0, 0.0)], 7, &T, Sort::Priority).is_empty()
        );
    }

    #[test]
    fn traffic_spike_is_medium() {
        let found = traffic_finding(400.0, 150.0, 7, &T).unwrap();
        assert_eq!(found.severity, Severity::Medium);
        assert!(found.title.starts_with("Visitors rose"));
    }

    #[test]
    fn outage_comes_from_cadence_state() {
        let input = OutageInput {
            state: "outage",
            silent_minutes: Some(600),
            expected_events: Some(40.0),
            summary: "No events for 10 h.",
            remedy: None,
        };
        let found = outage_finding(&input, 7).unwrap();
        assert_eq!(found.severity, Severity::High);
        assert_eq!(found.link.view, "settings");
        for state in ["healthy", "quiet", "noData"] {
            assert!(outage_finding(&OutageInput { state, ..input }, 7).is_none());
        }
    }

    #[test]
    fn priority_keeps_steep_decline_before_larger_losses() {
        let rows = vec![
            ("/urgent".into(), 40., 100.),
            ("/a".into(), 600., 1000.),
            ("/b".into(), 600., 1000.),
            ("/c".into(), 600., 1000.),
        ];
        let found = organic_findings(&rows, 7, &T, Sort::Priority);
        assert_eq!(found[0].severity, Severity::High);
        let by_loss = organic_findings(&rows, 7, &T, Sort::Opportunity);
        assert_eq!(by_loss.len(), MAX_PER_KIND);
        assert!(by_loss.iter().all(|item| item.opportunity == 400.));
    }

    #[test]
    fn organic_declines_only_and_capped() {
        let rows: Vec<_> = (0..6)
            .map(|n| (format!("/p{n}"), 10.0, 60.0 + n as f64))
            .chain([("/up".to_string(), 120.0, 40.0)])
            .collect();
        let found = organic_findings(&rows, 28, &T, Sort::Opportunity);
        assert_eq!(found.len(), MAX_PER_KIND);
        assert_eq!(found[0].evidence["path"], "/p5", "largest loss first");
        assert_eq!(found[0].link.filter, Some(("page".into(), "/p5".into())));
        assert!(found.iter().all(|f| f.kind == Kind::OrganicDecline));
    }

    #[test]
    fn new_referral_needs_no_history_and_volume() {
        let rows = vec![
            ("news.example".to_string(), 25.0, 0.0),
            ("old.example".to_string(), 80.0, 3.0),
        ];
        let found = referral_findings(&rows, 7, &T, Sort::Priority);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "New referral from news.example");
    }

    #[test]
    fn ai_change_both_directions() {
        assert_eq!(
            ai_finding(10.0, 60.0, 7, &T).unwrap().severity,
            Severity::Medium
        );
        assert_eq!(
            ai_finding(90.0, 30.0, 7, &T).unwrap().severity,
            Severity::Low
        );
    }

    #[test]
    fn device_conversion_drop_requires_significance() {
        let rows = vec![
            ("mobile".to_string(), 400.0, 8.0, 400.0, 40.0),
            // Same relative drop on tiny volume is ignored.
            ("tablet".to_string(), 20.0, 1.0, 20.0, 5.0),
            // Desktop is steady.
            ("desktop".to_string(), 500.0, 50.0, 500.0, 52.0),
        ];
        let found = device_findings(&rows, 7, &T, Sort::Priority);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Mobile conversion rate fell -80%");
        assert_eq!(found[0].opportunity, 32.0);
        assert_eq!(found[0].evidence["previousRate"], 10.0);
    }

    #[test]
    fn ranking_by_priority_or_opportunity() {
        let outage = outage_finding(
            &OutageInput {
                state: "outage",
                silent_minutes: None,
                expected_events: Some(4.0),
                summary: "",
                remedy: None,
            },
            7,
        )
        .unwrap();
        let referral =
            referral_findings(&[("big.example".into(), 900.0, 0.0)], 7, &T, Sort::Priority)
                .remove(0);
        let mut items = vec![("b", referral.clone()), ("a", outage.clone())];
        rank(&mut items, Sort::Priority, |i| &i.1, |i| i.0.to_string());
        assert_eq!(items[0].1.kind, Kind::TrackingOutage);
        rank(&mut items, Sort::Opportunity, |i| &i.1, |i| i.0.to_string());
        assert_eq!(items[0].1.kind, Kind::NewReferral);
        assert_eq!(Sort::parse(Some("bogus")), None);
        assert_eq!(Sort::parse(None), Some(Sort::Priority));
    }
}
