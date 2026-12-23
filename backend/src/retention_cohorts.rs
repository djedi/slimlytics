//! Return cohorts that need no identifier beyond the ones already stored.
//!
//! Visitor IDs rotate at UTC midnight (`identity::derive_ids`), so nothing can tell whether
//! someone came back on another day, and this report never pretends otherwise. It answers the
//! question the data supports: of the people who arrived on a UTC day, how many came back later
//! that same day? See docs/RETENTION_COHORTS.md for the definitions.
use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use serde_json::{json, Value};

/// A visitor returns only after this many minutes without any event; less is the same visit.
pub const INACTIVITY_MINUTES: i32 = 30;
/// Fewest eligible visitors for which a rate is shown; below it the rate is mostly noise.
pub const MIN_ELIGIBLE: i64 = 20;

/// A return window measured from cohort entry: start inclusive, end exclusive.
pub struct Interval {
    pub key: &'static str,
    pub start_minutes: i32,
    pub end_minutes: i32,
}

pub const INTERVALS: [Interval; 3] = [
    Interval {
        key: "30m-2h",
        start_minutes: INACTIVITY_MINUTES,
        end_minutes: 120,
    },
    Interval {
        key: "2h-6h",
        start_minutes: 120,
        end_minutes: 360,
    },
    Interval {
        key: "6h-12h",
        start_minutes: 360,
        end_minutes: 720,
    },
];

/// One row per UTC day and interval: day, interval number (from 1), visitors who entered,
/// visitors whose window ended before their ID rotated, and those of them who returned in it.
///
/// Partitions include the UTC day, so equal IDs on different days are never joined. A
/// visitor-day with any Global Privacy Control event is left out entirely.
///
/// Binds: $1 site, $2 start, $3 end, $4 excluded path patterns, $5 inactivity minutes,
/// $6 and $7 interval start and end minutes.
pub const COHORT_SQL: &str = "
WITH activity AS (
  SELECT visitor_id, (occurred_at AT TIME ZONE 'UTC')::date AS day, occurred_at, event_name,
         traffic_class='human' AND ingestion_source='browser' AND path NOT LIKE ALL($4::text[]) AS included,
         bool_or(privacy_mode='gpc') OVER (
           PARTITION BY (occurred_at AT TIME ZONE 'UTC')::date, visitor_id) AS opted_out
  FROM events
  WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
), timed AS (
  SELECT day, visitor_id, event_name, occurred_at,
         occurred_at - lag(occurred_at) OVER (
           PARTITION BY day, visitor_id ORDER BY occurred_at, (event_name='pageview') DESC)
           AS idle,
         min(occurred_at) FILTER (WHERE event_name='pageview')
           OVER (PARTITION BY day, visitor_id) AS entered
  FROM activity WHERE included AND NOT opted_out
), visitors AS (
  SELECT day, entered,
         array_agg(occurred_at) FILTER (WHERE event_name='pageview' AND occurred_at > entered
           AND idle >= make_interval(mins => $5)) AS returns
  FROM timed WHERE entered IS NOT NULL
  GROUP BY day, visitor_id, entered

), windows AS (
  SELECT v.day, i.number, v.returns,
         v.entered + make_interval(mins => i.starts) AS opens,
         v.entered + make_interval(mins => i.ends) AS closes,
         (v.day + 1)::timestamp AT TIME ZONE 'UTC' AS rotates
  FROM visitors v
  CROSS JOIN unnest($6::int4[], $7::int4[]) WITH ORDINALITY AS i(starts, ends, number)
)
SELECT day, number, count(*)::int8,
       count(*) FILTER (WHERE closes <= rotates)::int8,
       count(*) FILTER (WHERE closes <= rotates AND EXISTS (
         SELECT 1 FROM unnest(returns) AS r(at) WHERE r.at >= opens AND r.at < closes))::int8
FROM windows GROUP BY day, number ORDER BY day, number";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayStatus {
    /// The UTC day ended and all of its events are still retained.
    Complete,
    /// The UTC day has not ended, so returns can still happen.
    Incomplete,
    /// Some of the day is past the site's retention, so entries can no longer be told apart
    /// from returns.
    Expired,
}

impl DayStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::Expired => "unavailable",
        }
    }

    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::Complete => None,
            Self::Incomplete => Some("in-progress"),
            Self::Expired => Some("retention"),
        }
    }
}

/// Midnight UTC at the start of `day`.
pub fn day_start(day: NaiveDate) -> DateTime<Utc> {
    day.and_time(NaiveTime::MIN).and_utc()
}

/// `history_start` is the earliest instant whose events are certain to be retained.
pub fn day_status(day: NaiveDate, now: DateTime<Utc>, history_start: DateTime<Utc>) -> DayStatus {
    if day_start(day) < history_start {
        DayStatus::Expired
    } else if day_start(day + Days::new(1)) > now {
        DayStatus::Incomplete
    } else {
        DayStatus::Complete
    }
}

/// One interval of a cohort. Counts and rate are null whenever they could mislead.
pub fn cell(interval: &Interval, day: DayStatus, eligible: i64, returned: i64) -> Value {
    let complete = day == DayStatus::Complete;
    let rated = complete && eligible >= MIN_ELIGIBLE;
    let status = match day {
        DayStatus::Complete if rated => "available",
        DayStatus::Complete => "insufficient",
        other => other.name(),
    };
    json!({
        "key": interval.key,
        "status": status,
        "eligible": complete.then_some(eligible),
        "returned": rated.then_some(returned),
        "rate": rated.then(|| (returned as f64 / eligible as f64 * 10_000.0).round() / 10_000.0),
    })
}

/// Retention across days: unavailable for every site, because identifiers rotate daily.
pub fn long_term() -> Value {
    ["next-day", "next-week", "next-month"]
        .iter()
        .map(|key| json!({"key": key, "status": "unavailable", "reason": "identifier-rotation"}))
        .collect()
}
