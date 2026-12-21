//! Opt-in alert rules and a durable notification queue.
//!
//! Each user chooses, per site, which alerts they want. [`evaluate_alerts`] measures each site
//! once, decides per rule whether something started, is still going, or recovered, and queues a
//! notification only on a change of state. [`deliver_due`] drains the queue: in-app
//! notifications are delivered at once, webhooks are signed and retried with backoff until
//! [`MAX_ATTEMPTS`], after which the notification is marked failed and its owner can retry it.
//!
//! Deduplication: every notification has a unique dedupe key built from the rule, its firing
//! episode and the transition (or, for one-shot alerts, the milestone), and each rule's state is
//! row-locked while it is evaluated, so overlapping or repeated runs never queue duplicates.
//!
//! Tenant isolation: rules reference the membership that allows them and are deleted with it;
//! evaluation and delivery re-check membership; payloads carry only aggregate site figures,
//! never visitor identifiers, emails or form data.
use crate::webhooks::{send_signed_json, signing_secret};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::{collections::BTreeMap, future::Future};
use uuid::Uuid;

/// Delivery attempts before a webhook notification is marked failed.
pub const MAX_ATTEMPTS: i32 = 6;
/// Custom event names that count as a "page not found" view.
pub const NOT_FOUND_EVENTS: [&str; 5] = [
    "404",
    "notFound",
    "not_found",
    "pageNotFound",
    "page_not_found",
];
/// Daily human page views the previous week must average before traffic changes are judged.
const MIN_TRAFFIC_BASELINE: f64 = 20.0;
/// Bot requests in the last day needed before a bot spike is reported.
const MIN_BOT_REQUESTS: f64 = 50.0;
/// "Page not found" views in the last day needed before a 404 spike is reported.
const MIN_NOT_FOUND: f64 = 10.0;
/// Search impressions needed in each period before an average position is compared.
const MIN_RANKING_IMPRESSIONS: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    TrafficSpike,
    TrafficDrop,
    StaleTracking,
    FirstVisitor,
    FirstConversion,
    RevenueMilestone,
    BotSpike,
    RankingDrop,
    GoogleAuthFailure,
    BingAuthFailure,
    NewReferrer,
    NotFoundSpike,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::TrafficSpike,
        Kind::TrafficDrop,
        Kind::StaleTracking,
        Kind::FirstVisitor,
        Kind::FirstConversion,
        Kind::RevenueMilestone,
        Kind::BotSpike,
        Kind::RankingDrop,
        Kind::GoogleAuthFailure,
        Kind::BingAuthFailure,
        Kind::NewReferrer,
        Kind::NotFoundSpike,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::TrafficSpike => "trafficSpike",
            Kind::TrafficDrop => "trafficDrop",
            Kind::StaleTracking => "staleTracking",
            Kind::FirstVisitor => "firstVisitor",
            Kind::FirstConversion => "firstConversion",
            Kind::RevenueMilestone => "revenueMilestone",
            Kind::BotSpike => "botSpike",
            Kind::RankingDrop => "rankingDrop",
            Kind::GoogleAuthFailure => "googleAuthFailure",
            Kind::BingAuthFailure => "bingAuthFailure",
            Kind::NewReferrer => "newReferrer",
            Kind::NotFoundSpike => "notFoundSpike",
        }
    }

    pub fn parse(value: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::TrafficSpike => "Traffic spike",
            Kind::TrafficDrop => "Traffic drop",
            Kind::StaleTracking => "Tracking stopped",
            Kind::FirstVisitor => "First visitor",
            Kind::FirstConversion => "First conversion",
            Kind::RevenueMilestone => "Revenue milestone (site retention window)",
            Kind::BotSpike => "Bot spike",
            Kind::RankingDrop => "Search ranking drop",
            Kind::GoogleAuthFailure => "Google authorization failed",
            Kind::BingAuthFailure => "Bing authorization failed",
            Kind::NewReferrer => "New referrer",
            Kind::NotFoundSpike => "404 spike",
        }
    }

    /// What the threshold measures.
    pub fn unit(self) -> &'static str {
        match self {
            Kind::TrafficSpike | Kind::TrafficDrop | Kind::BotSpike | Kind::NotFoundSpike => {
                "percent"
            }
            Kind::StaleTracking => "hours",
            Kind::RevenueMilestone => "amount",
            Kind::RankingDrop => "positions",
            Kind::NewReferrer => "visitors",
            Kind::FirstVisitor
            | Kind::FirstConversion
            | Kind::GoogleAuthFailure
            | Kind::BingAuthFailure => "none",
        }
    }

    pub fn default_threshold(self) -> f64 {
        match self {
            Kind::TrafficSpike | Kind::NotFoundSpike => 100.0,
            Kind::TrafficDrop => 50.0,
            Kind::StaleTracking => 24.0,
            Kind::RevenueMilestone => 1000.0,
            Kind::BotSpike => 200.0,
            Kind::RankingDrop => 3.0,
            Kind::NewReferrer => 10.0,
            Kind::FirstVisitor
            | Kind::FirstConversion
            | Kind::GoogleAuthFailure
            | Kind::BingAuthFailure => 1.0,
        }
    }

    pub fn default_cooldown_minutes(self) -> i32 {
        match self {
            Kind::GoogleAuthFailure | Kind::BingAuthFailure | Kind::RankingDrop => 1440,
            _ => 360,
        }
    }

    /// Fires once per milestone and never "recovers".
    pub fn one_shot(self) -> bool {
        matches!(
            self,
            Kind::FirstVisitor | Kind::FirstConversion | Kind::RevenueMilestone
        )
    }

    /// Whether the end of an episode is worth telling the user about.
    pub fn sends_recovery(self) -> bool {
        !self.one_shot() && self != Kind::NewReferrer
    }
}

/// Site measurements at one instant. `None` means the signal is unavailable for this site
/// (not connected, not tracked, or too little history to judge).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metrics {
    /// Human page views in the last 24 hours, and the daily average over the 7 days before.
    pub traffic: Option<(f64, f64)>,
    pub bots: Option<(f64, f64)>,
    pub not_found: Option<(f64, f64)>,
    pub hours_since_last_event: Option<f64>,
    pub has_visitor: Option<bool>,
    pub has_conversion: Option<bool>,
    pub revenue_total: Option<f64>,
    /// Impression-weighted average Google position over the last 7 days and the 28 before.
    pub ranking: Option<(f64, f64)>,
    /// `Some(last_error)` when connected.
    pub google_error: Option<Option<String>>,
    pub bing_error: Option<Option<String>>,
    /// Referrer hosts first seen in the last day, with their visitors, most first.
    pub new_referrers: Option<Vec<(String, f64)>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Observation {
    Firing {
        value: f64,
        subject: String,
        title: String,
        detail: Value,
    },
    Clear {
        value: Option<f64>,
    },
    Unavailable,
}

fn percent_change(current: f64, baseline: f64) -> f64 {
    if baseline <= 0.0 {
        return if current > 0.0 { f64::INFINITY } else { 0.0 };
    }
    (current - baseline) * 100.0 / baseline
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Whether an integration error means the authorization itself needs attention.
pub fn is_auth_error(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    if message.ends_with("if this persists") || message.contains("was reconnected") {
        return false;
    }
    [
        "invalid api key",
        "invalidapikey",
        "invalid_grant",
        "unauthorized",
        "unauthorised",
        "revoked",
        "expired",
        "reconnect",
        "connect bing webmaster tools again",
        "authoriz",
        "permission",
        "forbidden",
        "401",
        "403",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn spike(
    pair: Option<(f64, f64)>,
    threshold: f64,
    min_current: f64,
    min_baseline: f64,
    title: &str,
) -> Observation {
    let Some((current, baseline)) = pair else {
        return Observation::Unavailable;
    };
    let change = percent_change(current, baseline);
    if baseline >= min_baseline && current >= min_current && change >= threshold {
        Observation::Firing {
            value: current,
            subject: String::new(),
            title: if change.is_finite() {
                format!("{title}: up {:.0}%", change)
            } else {
                format!("{title}: {current:.0} in the last day, none before")
            },
            detail: json!({"lastDay": current, "dailyBaseline": round1(baseline),
                           "changePercent": change.is_finite().then(|| round1(change))}),
        }
    } else {
        Observation::Clear {
            value: Some(current),
        }
    }
}

fn referrer_observation<'a>(
    hosts: impl Iterator<Item = &'a (String, f64)>,
    threshold: f64,
) -> Observation {
    let mut hosts = hosts;
    match hosts.find(|(_, visitors)| *visitors >= threshold) {
        Some((host, visitors)) => Observation::Firing {
            value: *visitors,
            subject: host.clone(),
            title: format!("New referrer {host} sent {visitors:.0} visitors"),
            detail: json!({"host": host, "visitors": visitors}),
        },
        None => Observation::Clear { value: None },
    }
}

/// Decides what a rule's signal currently says. Pure, so every threshold is unit-tested.
pub fn evaluate(kind: Kind, threshold: f64, m: &Metrics) -> Observation {
    let clear = |value: Option<f64>| Observation::Clear { value };
    match kind {
        Kind::TrafficSpike => spike(
            m.traffic,
            threshold,
            0.0,
            MIN_TRAFFIC_BASELINE,
            "Traffic spike",
        ),
        Kind::TrafficDrop => {
            let Some((current, baseline)) = m.traffic else {
                return Observation::Unavailable;
            };
            if baseline < MIN_TRAFFIC_BASELINE {
                return Observation::Unavailable;
            }
            let drop = -percent_change(current, baseline);
            if drop >= threshold {
                Observation::Firing {
                    value: current,
                    subject: String::new(),
                    title: format!("Traffic down {:.0}% in the last day", drop),
                    detail: json!({"lastDay": current, "dailyBaseline": round1(baseline),
                                   "changePercent": round1(-drop)}),
                }
            } else {
                clear(Some(current))
            }
        }
        Kind::BotSpike => spike(
            m.bots,
            threshold,
            MIN_BOT_REQUESTS,
            0.0,
            "Bot traffic spike",
        ),
        Kind::NotFoundSpike => spike(m.not_found, threshold, MIN_NOT_FOUND, 0.0, "404 spike"),
        Kind::StaleTracking => match m.hours_since_last_event {
            None => Observation::Unavailable,
            Some(hours) if hours >= threshold => Observation::Firing {
                value: hours,
                subject: String::new(),
                title: format!("No events received for {:.0} hours", hours.floor()),
                detail: json!({"hoursSinceLastEvent": round1(hours)}),
            },
            Some(hours) => clear(Some(hours)),
        },
        Kind::FirstVisitor => match m.has_visitor {
            None => Observation::Unavailable,
            Some(true) => Observation::Firing {
                value: 1.0,
                subject: "first".into(),
                title: "Your site received its first visitor".into(),
                detail: json!({}),
            },
            Some(false) => clear(None),
        },
        Kind::FirstConversion => match m.has_conversion {
            None => Observation::Unavailable,
            Some(true) => Observation::Firing {
                value: 1.0,
                subject: "first".into(),
                title: "Your site recorded its first conversion".into(),
                detail: json!({}),
            },
            Some(false) => clear(None),
        },
        Kind::RevenueMilestone => match m.revenue_total {
            None => Observation::Unavailable,
            Some(total) if total >= threshold => Observation::Firing {
                value: total,
                // Re-arms when the user sets a new milestone.
                subject: format!("{threshold}"),
                title: format!("Revenue in the site retention window reached {threshold}"),
                detail: json!({"revenue": round1(total), "milestone": threshold}),
            },
            Some(total) => clear(Some(total)),
        },
        Kind::RankingDrop => match m.ranking {
            None => Observation::Unavailable,
            // Position grows as rankings get worse.
            Some((recent, before)) if recent - before >= threshold => Observation::Firing {
                value: recent,
                subject: String::new(),
                title: format!("Average Google position fell from {before:.1} to {recent:.1}"),
                detail: json!({"position": round1(recent), "previousPosition": round1(before)}),
            },
            Some((recent, _)) => clear(Some(recent)),
        },
        Kind::GoogleAuthFailure | Kind::BingAuthFailure => {
            let (state, name) = if kind == Kind::GoogleAuthFailure {
                (&m.google_error, "Google Search Console")
            } else {
                (&m.bing_error, "Bing Webmaster Tools")
            };
            match state {
                None => Observation::Unavailable,
                Some(Some(error)) if is_auth_error(error) => Observation::Firing {
                    value: 1.0,
                    subject: String::new(),
                    title: format!("{name} needs to be reconnected"),
                    detail: json!({"reason": "authorizationRequired"}),
                },
                Some(_) => clear(None),
            }
        }
        Kind::NewReferrer => match &m.new_referrers {
            None => Observation::Unavailable,
            Some(hosts) => referrer_observation(hosts.iter(), threshold),
        },
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RuleState {
    pub firing: bool,
    pub episode: i64,
    pub subject: Option<String>,
    pub last_triggered_at: Option<DateTime<Utc>>,
    pub fired_once: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Queue a "triggered" notification and start a new episode.
    Trigger,
    /// Queue a "recovered" notification.
    Recover,
    /// The episode ended without anything worth sending.
    Reset,
    /// Would trigger, but the previous trigger was within the cooldown.
    Suppress,
    /// Nothing changed.
    Hold,
}

pub fn decide(
    kind: Kind,
    state: &RuleState,
    observation: &Observation,
    cooldown: Duration,
    now: DateTime<Utc>,
) -> Decision {
    match observation {
        Observation::Unavailable => Decision::Hold,
        Observation::Firing { subject, .. } if kind.one_shot() => {
            if state.fired_once.as_deref() == Some(subject.as_str()) {
                Decision::Hold
            } else {
                Decision::Trigger
            }
        }
        Observation::Firing { subject, .. } => {
            if state.firing && state.subject.as_deref() == Some(subject.as_str()) {
                Decision::Hold
            } else if state
                .last_triggered_at
                .is_some_and(|at| at + cooldown > now)
            {
                Decision::Suppress
            } else {
                Decision::Trigger
            }
        }
        Observation::Clear { .. } if state.firing => {
            if kind.sends_recovery() {
                Decision::Recover
            } else {
                Decision::Reset
            }
        }
        Observation::Clear { .. } => Decision::Hold,
    }
}

/// Wait before the next delivery attempt, after `attempts` failures: 1, 4, 16, 64 minutes...
/// capped at six hours.
pub fn retry_delay(attempts: i32) -> Duration {
    let exponent = attempts.clamp(1, 10) as u32 - 1;
    Duration::minutes(4_i64.pow(exponent)).min(Duration::hours(6))
}

pub fn dedupe_key(
    rule: Uuid,
    kind: Kind,
    decision: Decision,
    episode: i64,
    subject: &str,
) -> String {
    if kind.one_shot() {
        format!("{rule}:once:{subject}")
    } else if decision == Decision::Recover {
        format!("{rule}:{episode}:recovered")
    } else {
        format!("{rule}:{episode}:triggered")
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationSummary {
    pub evaluated: u64,
    pub triggered: u64,
    pub recovered: u64,
    pub suppressed: u64,
    pub unavailable: u64,
}

type RuleRow = (Uuid, Uuid, String, f64, i32, String);

/// Evaluates every enabled rule whose owner is still a member of its site.
pub async fn evaluate_alerts(
    pool: &PgPool,
    now: DateTime<Utc>,
) -> Result<EvaluationSummary, sqlx::Error> {
    let rules: Vec<RuleRow> = sqlx::query_as(
        "SELECT r.id,r.site_id,r.kind,r.threshold,r.cooldown_minutes,r.channel
         FROM alert_rules r
         JOIN site_memberships m ON m.site_id=r.site_id AND m.user_id=r.user_id
         WHERE r.enabled AND (r.channel='inApp' OR m.role IN ('owner','admin')) ORDER BY r.site_id,r.id",
    )
    .fetch_all(pool)
    .await?;
    let mut by_site: BTreeMap<Uuid, Vec<RuleRow>> = BTreeMap::new();
    for rule in rules {
        by_site.entry(rule.1).or_default().push(rule);
    }
    let mut summary = EvaluationSummary::default();
    for (site, rules) in by_site {
        let kinds: Vec<Kind> = rules.iter().filter_map(|r| Kind::parse(&r.2)).collect();
        let metrics = match measure(pool, site, now, &kinds).await {
            Ok(metrics) => metrics,
            Err(error) => {
                tracing::warn!(%site, %error, "alert measurement failed");
                continue;
            }
        };
        let site_info: Option<(String, String)> =
            sqlx::query_as("SELECT name,domain FROM sites WHERE id=$1")
                .bind(site)
                .fetch_optional(pool)
                .await?;
        let Some((name, domain)) = site_info else {
            continue;
        };
        for (rule, _, kind, threshold, cooldown, channel) in rules {
            let Some(kind) = Kind::parse(&kind) else {
                continue;
            };
            let mut observation = evaluate(kind, threshold, &metrics);
            summary.evaluated += 1;
            let context = RuleContext {
                rule,
                site,
                kind,
                threshold,
                cooldown: Duration::minutes(cooldown.into()),
                channel: &channel,
                site_name: &name,
                site_domain: &domain,
            };
            match apply(pool, &context, &mut observation, &metrics, now).await? {
                Decision::Trigger => summary.triggered += 1,
                Decision::Recover => summary.recovered += 1,
                Decision::Suppress => summary.suppressed += 1,
                _ if observation == Observation::Unavailable => summary.unavailable += 1,
                _ => {}
            }
        }
    }
    Ok(summary)
}

struct RuleContext<'a> {
    rule: Uuid,
    site: Uuid,
    kind: Kind,
    threshold: f64,
    cooldown: Duration,
    channel: &'a str,
    site_name: &'a str,
    site_domain: &'a str,
}

type StateRow = (
    String,
    i64,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<DateTime<Utc>>,
);

async fn apply(
    pool: &PgPool,
    c: &RuleContext<'_>,
    observation: &mut Observation,
    metrics: &Metrics,
    now: DateTime<Utc>,
) -> Result<Decision, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // Discard stale measurements if a rule changed or was removed while measuring.
    if sqlx::query(
        "SELECT id FROM alert_rules WHERE id=$1 AND enabled AND threshold=$2
                   AND cooldown_minutes=$3 AND channel=$4 FOR UPDATE",
    )
    .bind(c.rule)
    .bind(c.threshold)
    .bind(c.cooldown.num_minutes() as i32)
    .bind(c.channel)
    .fetch_optional(&mut *tx)
    .await?
    .is_none()
    {
        return Ok(Decision::Hold);
    }
    sqlx::query("INSERT INTO alert_states(rule_id) VALUES($1) ON CONFLICT DO NOTHING")
        .bind(c.rule)
        .execute(&mut *tx)
        .await?;
    // The row lock serializes concurrent evaluators for this rule.
    let row: StateRow = sqlx::query_as(
        "SELECT status,episode,subject,last_triggered_at,fired_once,last_evaluated_at
         FROM alert_states WHERE rule_id=$1 FOR UPDATE",
    )
    .bind(c.rule)
    .fetch_one(&mut *tx)
    .await?;
    if row
        .5
        .is_some_and(|last| last.timestamp_micros() >= now.timestamp_micros())
    {
        return Ok(Decision::Hold);
    }
    // Pick the highest-volume unseen host under the same lock as enqueueing.
    if c.kind == Kind::NewReferrer && matches!(observation, Observation::Firing { .. }) {
        let seen: Vec<String> = sqlx::query_scalar(
            "SELECT payload->>'subject' FROM alert_notifications WHERE rule_id=$1
             AND (payload->>'occurredAt')::timestamptz > $2",
        )
        .bind(c.rule)
        .bind(now - Duration::days(1))
        .fetch_all(&mut *tx)
        .await?;
        let seen: std::collections::HashSet<_> = seen.into_iter().collect();
        *observation = referrer_observation(
            metrics
                .new_referrers
                .iter()
                .flatten()
                .filter(|(host, _)| !seen.contains(host)),
            c.threshold,
        );
    }
    let state = RuleState {
        firing: row.0 == "firing",
        episode: row.1,
        subject: row.2,
        last_triggered_at: row.3,
        fired_once: row.4,
    };
    let decision = decide(c.kind, &state, observation, c.cooldown, now);
    let (value, subject) = match observation {
        Observation::Firing { value, subject, .. } => (Some(*value), Some(subject.clone())),
        Observation::Clear { value } => (*value, None),
        Observation::Unavailable => (None, None),
    };
    let availability = if *observation == Observation::Unavailable {
        "unavailable"
    } else {
        "available"
    };
    let episode = if decision == Decision::Trigger {
        state.episode + 1
    } else {
        state.episode
    };
    let (status, new_subject) = match decision {
        Decision::Trigger if !c.kind.one_shot() => ("firing", subject.clone()),
        Decision::Recover | Decision::Reset => ("ok", None),
        _ => (
            if state.firing { "firing" } else { "ok" },
            state.subject.clone(),
        ),
    };
    let fired_once = match (decision, c.kind.one_shot()) {
        (Decision::Trigger, true) => subject.clone(),
        _ => state.fired_once.clone(),
    };
    sqlx::query(
        "UPDATE alert_states SET status=$2,availability=$3,episode=$4,subject=$5,last_value=$6,
           last_evaluated_at=$7,fired_once=$8,
           last_triggered_at=CASE WHEN $9 THEN $7 ELSE last_triggered_at END,
           last_recovered_at=CASE WHEN $10 THEN $7 ELSE last_recovered_at END,
           last_suppressed_at=CASE WHEN $11 THEN $7 ELSE last_suppressed_at END
         WHERE rule_id=$1",
    )
    .bind(c.rule)
    .bind(status)
    .bind(availability)
    .bind(episode)
    .bind(new_subject)
    .bind(value)
    .bind(now)
    .bind(fired_once)
    .bind(decision == Decision::Trigger)
    .bind(matches!(decision, Decision::Recover | Decision::Reset))
    .bind(decision == Decision::Suppress)
    .execute(&mut *tx)
    .await?;
    if matches!(decision, Decision::Trigger | Decision::Recover) {
        let subject = subject.or(state.subject.clone()).unwrap_or_default();
        let key = dedupe_key(c.rule, c.kind, decision, episode, &subject);
        let payload = payload(c, decision, observation, &subject, now);
        sqlx::query(
            "INSERT INTO alert_notifications
               (rule_id,user_id,site_id,kind,transition,dedupe_key,channel,payload,next_attempt_at)
             SELECT id,user_id,site_id,kind,$2,$3,$4,$5,$6 FROM alert_rules WHERE id=$1
             ON CONFLICT (dedupe_key) DO NOTHING",
        )
        .bind(c.rule)
        .bind(if decision == Decision::Trigger {
            "triggered"
        } else {
            "recovered"
        })
        .bind(key)
        .bind(c.channel)
        .bind(payload)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(decision)
}

fn payload(
    c: &RuleContext<'_>,
    decision: Decision,
    observation: &Observation,
    subject: &str,
    now: DateTime<Utc>,
) -> Value {
    let (title, value, detail) = match observation {
        Observation::Firing {
            title,
            value,
            detail,
            ..
        } => (title.clone(), Some(*value), detail.clone()),
        Observation::Clear { value } => {
            (format!("{} recovered", c.kind.label()), *value, json!({}))
        }
        Observation::Unavailable => (c.kind.label().to_owned(), None, json!({})),
    };
    json!({
        "type": "slimlytics.alert",
        "schemaVersion": "2026-12-21",
        "kind": c.kind.as_str(),
        "label": c.kind.label(),
        "transition": if decision == Decision::Recover { "recovered" } else { "triggered" },
        "site": {"id": c.site, "name": c.site_name, "domain": c.site_domain},
        "title": title,
        "value": value,
        "threshold": c.threshold,
        "unit": c.kind.unit(),
        "subject": (!subject.is_empty() && !c.kind.one_shot()).then_some(subject),
        "detail": detail,
        "occurredAt": now,
        "link": format!("/app/{}", c.site),
    })
}

/// Measures only what the given kinds need, all relative to `now`.
pub async fn measure(
    pool: &PgPool,
    site: Uuid,
    now: DateTime<Utc>,
    kinds: &[Kind],
) -> Result<Metrics, sqlx::Error> {
    let needs = |list: &[Kind]| kinds.iter().any(|kind| list.contains(kind));
    let mut m = Metrics::default();
    let first_seen: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT min(occurred_at) FROM events WHERE site_id=$1 AND occurred_at<=$2",
    )
    .bind(site)
    .bind(now)
    .fetch_one(pool)
    .await?;
    // Use elapsed days: the counts include partial days of tracking.
    let baseline_days = first_seen
        .map(|first| {
            let span = (now - Duration::days(1) - first).num_seconds() as f64 / 86_400.0;
            span.clamp(0.0, 7.0)
        })
        .unwrap_or(0.0);
    if needs(&[
        Kind::TrafficSpike,
        Kind::TrafficDrop,
        Kind::BotSpike,
        Kind::NotFoundSpike,
    ]) {
        let names: Vec<String> = NOT_FOUND_EVENTS.iter().map(|s| (*s).to_owned()).collect();
        let row: (f64, f64, f64, f64, f64, f64, bool) = sqlx::query_as(
            "SELECT
               count(*) FILTER (WHERE traffic_class='human' AND event_name='pageview' AND occurred_at>$2-interval '1 day')::float8,
               count(*) FILTER (WHERE traffic_class='human' AND event_name='pageview' AND occurred_at<=$2-interval '1 day')::float8,
               count(*) FILTER (WHERE traffic_class='bot' AND occurred_at>$2-interval '1 day')::float8,
               count(*) FILTER (WHERE traffic_class='bot' AND occurred_at<=$2-interval '1 day')::float8,
               count(*) FILTER (WHERE traffic_class<>'bot' AND event_name=ANY($3) AND occurred_at>$2-interval '1 day')::float8,
               count(*) FILTER (WHERE traffic_class<>'bot' AND event_name=ANY($3) AND occurred_at<=$2-interval '1 day')::float8,
               COALESCE(bool_or(event_name=ANY($3)),false)
             FROM events WHERE site_id=$1 AND occurred_at>$2-interval '8 days' AND occurred_at<=$2",
        )
        .bind(site)
        .bind(now)
        .bind(&names)
        .fetch_one(pool)
        .await?;
        // A previous spike proves support even after the counting window ages out.
        if needs(&[Kind::NotFoundSpike]) && row.4 == 0.0 && !row.6 && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM alert_rules r JOIN alert_states s ON s.rule_id=r.id
             WHERE r.site_id=$1 AND r.enabled AND r.kind='notFoundSpike' AND s.last_triggered_at IS NOT NULL)",
        ).bind(site).fetch_one(pool).await? {
            m.not_found = Some((0.0, 0.0));
        }
        // Fewer than three days of history cannot say what is normal.
        if baseline_days >= 3.0 {
            m.traffic = Some((row.0, row.1 / baseline_days));
            m.bots = Some((row.2, row.3 / baseline_days));
            if row.6 {
                m.not_found = Some((row.4, row.5 / baseline_days));
            }
        }
    }
    if needs(&[Kind::StaleTracking]) {
        let last: Option<Option<DateTime<Utc>>> =
            sqlx::query_scalar("SELECT last_accepted_at FROM collection_health WHERE site_id=$1")
                .bind(site)
                .fetch_optional(pool)
                .await?;
        m.hours_since_last_event = last
            .flatten()
            .map(|at| (now - at).num_seconds().max(0) as f64 / 3600.0);
    }
    if needs(&[Kind::FirstVisitor]) {
        m.has_visitor = Some(
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM events WHERE site_id=$1 AND traffic_class='human'
               AND event_name='pageview' AND occurred_at<=$2)",
            )
            .bind(site)
            .bind(now)
            .fetch_one(pool)
            .await?,
        );
    }
    if needs(&[Kind::FirstConversion]) {
        m.has_conversion = Some(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM goal_completions WHERE site_id=$1 AND occurred_at<=$2)",
        )
        .bind(site)
        .bind(now)
        .fetch_one(pool)
        .await?);
    }
    if needs(&[Kind::RevenueMilestone]) {
        m.revenue_total = Some(sqlx::query_scalar(
            "SELECT COALESCE(sum(revenue_amount),0)::float8 FROM events
             WHERE site_id=$1 AND revenue_amount IS NOT NULL AND traffic_class<>'bot' AND occurred_at<=$2
             AND occurred_at > $2 - (SELECT make_interval(days => retention_days) FROM sites WHERE id=$1)",
        )
        .bind(site)
        .bind(now)
        .fetch_one(pool)
        .await?);
    }
    if needs(&[Kind::RankingDrop]) {
        let row: (Option<f64>, Option<f64>, Option<f64>, Option<f64>) = sqlx::query_as(
            "SELECT
               sum(position*impressions) FILTER (WHERE metric_date>$2::date-7),
               sum(impressions) FILTER (WHERE metric_date>$2::date-7),
               sum(position*impressions) FILTER (WHERE metric_date<=$2::date-7),
               sum(impressions) FILTER (WHERE metric_date<=$2::date-7)
             FROM search_console_metrics
             WHERE site_id=$1 AND metric_date>$2::date-35 AND metric_date<=$2::date",
        )
        .bind(site)
        .bind(now.date_naive())
        .fetch_one(pool)
        .await?;
        if let (Some(a), Some(ai), Some(b), Some(bi)) = row {
            if ai >= MIN_RANKING_IMPRESSIONS && bi >= MIN_RANKING_IMPRESSIONS {
                m.ranking = Some((a / ai, b / bi));
            }
        }
    }
    if needs(&[Kind::GoogleAuthFailure]) {
        m.google_error = sqlx::query_scalar(
            "SELECT last_error FROM search_console_integrations WHERE site_id=$1",
        )
        .bind(site)
        .fetch_optional(pool)
        .await?;
    }
    if needs(&[Kind::BingAuthFailure]) {
        m.bing_error = sqlx::query_scalar(
            "SELECT last_error FROM bing_webmaster_integrations WHERE site_id=$1",
        )
        .bind(site)
        .fetch_optional(pool)
        .await?;
    }
    // The current day plus the entire preceding 30-day comparison window.
    if needs(&[Kind::NewReferrer])
        && first_seen.is_some_and(|first| first <= now - Duration::days(31))
        && sqlx::query_scalar::<_, bool>("SELECT retention_days >= 31 AND (tracking_history_start IS NULL OR tracking_history_start <= $2) FROM sites WHERE id=$1")
            .bind(site)
            .bind(now - Duration::days(31))
            .fetch_optional(pool)
            .await?
            .unwrap_or(false)
    {
        m.new_referrers = Some(
            sqlx::query_as(
                "WITH recent AS (
                   SELECT lower(referrer_host) host, count(DISTINCT visitor_id)::float8 visitors
                   FROM events
                   WHERE site_id=$1 AND traffic_class='human' AND referrer_host IS NOT NULL
                     AND referrer_host<>'' AND occurred_at>$2-interval '1 day' AND occurred_at<=$2
                   GROUP BY 1
                 )
                 SELECT r.host,r.visitors FROM recent r, sites s
                 WHERE s.id=$1 AND r.host<>lower(s.domain) AND r.host<>'www.'||lower(s.domain)
                   AND NOT r.host=ANY(SELECT lower(d) FROM unnest(s.internal_domains) d)
                   AND NOT EXISTS (
                     SELECT 1 FROM events p WHERE p.site_id=$1 AND p.traffic_class='human'
                       AND lower(p.referrer_host)=r.host
                       AND p.occurred_at>$2-interval '31 days' AND p.occurred_at<=$2-interval '1 day')
                 ORDER BY r.visitors DESC,r.host",
            )
            .bind(site)
            .bind(now)
            .fetch_all(pool)
            .await?,
        );
    }
    Ok(m)
}

/// Sends a webhook notification. Implemented by [`WebhookSender`]; tests substitute their own.
pub trait Sender {
    fn send(
        &self,
        url: &str,
        payload: &Value,
        secret: &str,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

/// Signed HTTPS delivery to public hosts only (see [`crate::webhooks`]).
pub struct WebhookSender;

impl Sender for WebhookSender {
    async fn send(&self, url: &str, payload: &Value, secret: &str) -> Result<(), String> {
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            send_signed_json(url, payload, secret),
        )
        .await
        .map_err(|_| "webhook timed out".to_owned())?
        .map(|_| ())
        .map_err(|_| "webhook delivery failed".to_owned())
    }
}

/// The secret a rule's webhook deliveries are signed with.
pub fn rule_signing_secret(identity_secret: &[u8], rule: Uuid) -> String {
    signing_secret(identity_secret, rule)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliverySummary {
    pub delivered: u64,
    pub retried: u64,
    pub failed: u64,
    pub cancelled: u64,
}

type ClaimRow = (Uuid, Uuid, String, Value, i32);

/// Delivers due notifications. Each is claimed with a short lease, so a crashed worker's claim
/// is picked up again later and concurrent workers never deliver the same one at once.
pub async fn deliver_due(
    pool: &PgPool,
    identity_secret: &[u8],
    sender: &impl Sender,
    now: DateTime<Utc>,
) -> Result<DeliverySummary, sqlx::Error> {
    let mut summary = DeliverySummary::default();
    let started = std::time::Instant::now();
    for _ in 0..200 {
        // Leave room for one final 20-second attempt before the next minute.
        if started.elapsed().as_secs() >= 40 {
            break;
        }
        let now = now + Duration::milliseconds(started.elapsed().as_millis() as i64);
        let lease = now + Duration::minutes(2);
        let claimed: Option<ClaimRow> = sqlx::query_as(
            "UPDATE alert_notifications SET status='delivering',locked_until=$2
             WHERE id=(
               SELECT n.id FROM alert_notifications n
               WHERE ((n.status='pending' AND n.next_attempt_at<=$1)
                  OR (n.status='delivering' AND n.locked_until<=$1))
                 AND NOT EXISTS (
                   SELECT 1 FROM alert_notifications prior
                   WHERE prior.rule_id=n.rule_id AND prior.enqueue_order<n.enqueue_order
                     AND prior.status IN ('pending','delivering','failed'))
               ORDER BY next_attempt_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING id,rule_id,channel,payload,attempts",
        )
        .bind(now)
        .bind(lease)
        .fetch_optional(pool)
        .await?;
        let Some((id, rule, channel, payload, attempts)) = claimed else {
            break;
        };
        let target: Option<(bool, Option<String>)> = sqlx::query_as(
            "SELECT r.enabled,r.webhook_url FROM alert_rules r
             JOIN site_memberships m ON m.site_id=r.site_id AND m.user_id=r.user_id
             JOIN alert_notifications n ON n.rule_id=r.id AND n.user_id=r.user_id AND n.site_id=r.site_id
             WHERE r.id=$1 AND n.id=$2 AND n.status='delivering' AND n.locked_until=$3
               AND r.channel=n.channel AND (r.channel='inApp' OR m.role IN ('owner','admin'))",
        )
        .bind(rule)
        .bind(id).bind(lease)
        .fetch_optional(pool)
        .await?;
        let outcome = match target {
            None => Err(("cancelled", "access to the site was removed".to_owned())),
            Some((false, _)) => Err(("cancelled", "the alert was turned off".to_owned())),
            Some(_) if channel == "inApp" => Ok(()),
            Some((true, Some(url))) => sender
                .send(&url, &payload, &rule_signing_secret(identity_secret, rule))
                .await
                .map_err(|error| ("retry", error)),
            Some((true, None)) => Err(("cancelled", "no webhook URL is configured".to_owned())),
        };
        let attempts = attempts + 1;
        match outcome {
            Ok(()) => {
                summary.delivered += 1;
                sqlx::query(
                    "UPDATE alert_notifications SET status='delivered',attempts=$2,delivered_at=$3,
                       locked_until=NULL,last_error=NULL WHERE id=$1 AND locked_until=$4",
                )
                .bind(id)
                .bind(attempts)
                .bind(now)
                .bind(lease)
                .execute(pool)
                .await?;
            }
            Err((kind, error)) => {
                let error: String = error.chars().take(500).collect();
                let status = if kind == "cancelled" {
                    summary.cancelled += 1;
                    "cancelled"
                } else if attempts >= MAX_ATTEMPTS {
                    summary.failed += 1;
                    "failed"
                } else {
                    summary.retried += 1;
                    "pending"
                };
                sqlx::query(
                    "UPDATE alert_notifications SET status=$2,attempts=$3,last_error=$4,
                       next_attempt_at=$5,locked_until=NULL WHERE id=$1 AND locked_until=$6",
                )
                .bind(id)
                .bind(status)
                .bind(if kind == "cancelled" {
                    attempts - 1
                } else {
                    attempts
                })
                .bind(error)
                .bind(now + retry_delay(attempts))
                .bind(lease)
                .execute(pool)
                .await?;
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap() + Duration::minutes(minutes)
    }

    fn firing(subject: &str) -> Observation {
        Observation::Firing {
            value: 1.0,
            subject: subject.into(),
            title: String::new(),
            detail: json!({}),
        }
    }

    #[test]
    fn kinds_round_trip_and_cover_the_roadmap() {
        assert_eq!(Kind::ALL.len(), 12);
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
            assert!(kind.default_threshold() > 0.0);
            assert_eq!(serde_json::to_value(kind).unwrap(), json!(kind.as_str()));
        }
        assert_eq!(Kind::parse("weather"), None);
    }

    #[test]
    fn traffic_drop_and_spike_need_volume_and_a_large_change() {
        let m = |current, baseline| Metrics {
            traffic: Some((current, baseline)),
            ..Default::default()
        };
        assert!(matches!(
            evaluate(Kind::TrafficDrop, 50.0, &m(10.0, 100.0)),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::TrafficDrop, 50.0, &m(60.0, 100.0)),
            Observation::Clear { .. }
        ));
        // Too small to judge.
        assert_eq!(
            evaluate(Kind::TrafficDrop, 50.0, &m(0.0, 5.0)),
            Observation::Unavailable
        );
        assert!(matches!(
            evaluate(Kind::TrafficSpike, 100.0, &m(250.0, 100.0)),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::TrafficSpike, 100.0, &m(150.0, 100.0)),
            Observation::Clear { .. }
        ));
        assert!(matches!(
            evaluate(Kind::TrafficSpike, 100.0, &m(50.0, 5.0)),
            Observation::Clear { .. }
        ));
        assert_eq!(
            evaluate(Kind::TrafficSpike, 100.0, &Metrics::default()),
            Observation::Unavailable
        );
    }

    #[test]
    fn bot_and_not_found_spikes() {
        let m = Metrics {
            bots: Some((400.0, 50.0)),
            not_found: Some((12.0, 0.0)),
            ..Default::default()
        };
        assert!(matches!(
            evaluate(Kind::BotSpike, 200.0, &m),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::NotFoundSpike, 100.0, &m),
            Observation::Firing { .. }
        ));
        let quiet = Metrics {
            bots: Some((20.0, 1.0)),
            not_found: Some((3.0, 0.0)),
            ..Default::default()
        };
        assert!(matches!(
            evaluate(Kind::BotSpike, 200.0, &quiet),
            Observation::Clear { .. }
        ));
        assert!(matches!(
            evaluate(Kind::NotFoundSpike, 100.0, &quiet),
            Observation::Clear { .. }
        ));
        // Sites that never report 404s have no 404 signal.
        assert_eq!(
            evaluate(Kind::NotFoundSpike, 100.0, &Metrics::default()),
            Observation::Unavailable
        );
    }

    #[test]
    fn stale_tracking_milestones_and_rankings() {
        let m = Metrics {
            hours_since_last_event: Some(30.0),
            has_visitor: Some(true),
            has_conversion: Some(false),
            revenue_total: Some(150.0),
            ranking: Some((9.0, 4.0)),
            ..Default::default()
        };
        assert!(matches!(
            evaluate(Kind::StaleTracking, 24.0, &m),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::StaleTracking, 48.0, &m),
            Observation::Clear { .. }
        ));
        assert!(matches!(
            evaluate(Kind::FirstVisitor, 1.0, &m),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::FirstConversion, 1.0, &m),
            Observation::Clear { .. }
        ));
        match evaluate(Kind::RevenueMilestone, 100.0, &m) {
            Observation::Firing { subject, .. } => assert_eq!(subject, "100"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            evaluate(Kind::RevenueMilestone, 1000.0, &m),
            Observation::Clear { .. }
        ));
        assert!(matches!(
            evaluate(Kind::RankingDrop, 3.0, &m),
            Observation::Firing { .. }
        ));
        assert!(matches!(
            evaluate(Kind::RankingDrop, 6.0, &m),
            Observation::Clear { .. }
        ));
    }

    #[test]
    fn authorization_failures_only_for_auth_errors_on_connected_integrations() {
        assert!(!is_auth_error(
            "Scheduled refresh failed; reconnect the integration if this persists"
        ));
        assert!(is_auth_error(
            "Bing Webmaster Tools rejected the request: Invalid API key"
        ));
        let m = |error: Option<Option<&str>>| Metrics {
            google_error: error.map(|e| e.map(str::to_owned)),
            bing_error: error.map(|e| e.map(str::to_owned)),
            ..Default::default()
        };
        for kind in [Kind::GoogleAuthFailure, Kind::BingAuthFailure] {
            assert_eq!(evaluate(kind, 1.0, &m(None)), Observation::Unavailable);
            assert!(matches!(
                evaluate(kind, 1.0, &m(Some(None))),
                Observation::Clear { .. }
            ));
            assert!(matches!(
                evaluate(
                    kind,
                    1.0,
                    &m(Some(Some(
                        "token has been expired or revoked (invalid_grant)"
                    )))
                ),
                Observation::Firing { .. }
            ));
            assert!(matches!(
                evaluate(
                    kind,
                    1.0,
                    &m(Some(Some("No matching Search Console property")))
                ),
                Observation::Clear { .. }
            ));
        }
    }

    #[test]
    fn new_referrer_needs_enough_visitors() {
        let m = Metrics {
            new_referrers: Some(vec![
                ("news.example".into(), 12.0),
                ("tiny.example".into(), 2.0),
            ]),
            ..Default::default()
        };
        match evaluate(Kind::NewReferrer, 10.0, &m) {
            Observation::Firing { subject, .. } => assert_eq!(subject, "news.example"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            evaluate(Kind::NewReferrer, 20.0, &m),
            Observation::Clear { .. }
        ));
    }

    #[test]
    fn state_machine_dedupes_cools_down_and_recovers() {
        let cooldown = Duration::minutes(60);
        let ok = RuleState::default();
        assert_eq!(
            decide(Kind::TrafficDrop, &ok, &firing(""), cooldown, at(0)),
            Decision::Trigger
        );
        let on = RuleState {
            firing: true,
            episode: 1,
            subject: Some(String::new()),
            last_triggered_at: Some(at(0)),
            fired_once: None,
        };
        // Still firing: no duplicate.
        assert_eq!(
            decide(Kind::TrafficDrop, &on, &firing(""), cooldown, at(5)),
            Decision::Hold
        );
        let clear = Observation::Clear { value: None };
        assert_eq!(
            decide(Kind::TrafficDrop, &on, &clear, cooldown, at(6)),
            Decision::Recover
        );
        let recovered = RuleState {
            firing: false,
            subject: None,
            ..on.clone()
        };
        assert_eq!(
            decide(Kind::TrafficDrop, &recovered, &firing(""), cooldown, at(30)),
            Decision::Suppress
        );
        assert_eq!(
            decide(Kind::TrafficDrop, &recovered, &firing(""), cooldown, at(61)),
            Decision::Trigger
        );
        // Unavailable never changes anything.
        assert_eq!(
            decide(
                Kind::TrafficDrop,
                &on,
                &Observation::Unavailable,
                cooldown,
                at(7)
            ),
            Decision::Hold
        );
        // A different new referrer is a new episode; its end is silent.
        let referrer = RuleState {
            subject: Some("a.example".into()),
            last_triggered_at: Some(at(0)),
            ..on.clone()
        };
        assert_eq!(
            decide(
                Kind::NewReferrer,
                &referrer,
                &firing("b.example"),
                cooldown,
                at(90)
            ),
            Decision::Trigger
        );
        assert_eq!(
            decide(Kind::NewReferrer, &referrer, &clear, cooldown, at(90)),
            Decision::Reset
        );
    }

    #[test]
    fn one_shot_alerts_fire_once_per_milestone() {
        let cooldown = Duration::minutes(60);
        let fresh = RuleState::default();
        assert_eq!(
            decide(
                Kind::FirstVisitor,
                &fresh,
                &firing("first"),
                cooldown,
                at(0)
            ),
            Decision::Trigger
        );
        let done = RuleState {
            fired_once: Some("first".into()),
            last_triggered_at: Some(at(0)),
            ..fresh
        };
        assert_eq!(
            decide(
                Kind::FirstVisitor,
                &done,
                &firing("first"),
                cooldown,
                at(500)
            ),
            Decision::Hold
        );
        assert_eq!(
            decide(
                Kind::FirstVisitor,
                &done,
                &Observation::Clear { value: None },
                cooldown,
                at(500)
            ),
            Decision::Hold
        );
        // A new revenue milestone re-arms, even inside the cooldown.
        let revenue = RuleState {
            fired_once: Some("100".into()),
            ..done
        };
        assert_eq!(
            decide(
                Kind::RevenueMilestone,
                &revenue,
                &firing("500"),
                cooldown,
                at(1)
            ),
            Decision::Trigger
        );
    }

    #[test]
    fn dedupe_keys_and_backoff() {
        let rule = Uuid::nil();
        assert_eq!(
            dedupe_key(rule, Kind::TrafficDrop, Decision::Trigger, 3, ""),
            format!("{rule}:3:triggered")
        );
        assert_eq!(
            dedupe_key(rule, Kind::TrafficDrop, Decision::Recover, 3, ""),
            format!("{rule}:3:recovered")
        );
        assert_eq!(
            dedupe_key(rule, Kind::RevenueMilestone, Decision::Trigger, 9, "100"),
            format!("{rule}:once:100")
        );
        assert_eq!(retry_delay(1), Duration::minutes(1));
        assert_eq!(retry_delay(2), Duration::minutes(4));
        assert_eq!(retry_delay(3), Duration::minutes(16));
        assert_eq!(retry_delay(9), Duration::hours(6));
        let total: i64 = (1..MAX_ATTEMPTS)
            .map(|n| retry_delay(n).num_minutes())
            .sum();
        assert!(total < 24 * 60, "a failing webhook gives up within a day");
    }
}
