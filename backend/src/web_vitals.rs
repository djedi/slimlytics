//! Core Web Vitals (LCP, INP, CLS) reported by the browser tracker as `web_vital` events.
//!
//! The tracker only sends them when a site opts in, samples page loads, and honours consent,
//! GPC and opt-outs. Each event carries just `metric` and `value`; device and page come from the
//! event itself. Reports show the 75th percentile, withheld below `MIN_SAMPLES`.
use serde_json::{json, Value};

/// Event name the tracker uses for Core Web Vitals; its properties are reserved.
pub const WEB_VITAL_EVENT: &str = "web_vital";
/// Metrics in display order.
pub const METRICS: [&str; 3] = ["LCP", "INP", "CLS"];
/// Fewest samples for which a p75 is shown; below it the percentile is too noisy to act on.
pub const MIN_SAMPLES: i64 = 20;

/// Largest value accepted for a metric (milliseconds for LCP/INP, unitless score for CLS).
pub fn max_value(metric: &str) -> Option<f64> {
    match metric {
        "LCP" | "INP" => Some(600_000.0),
        "CLS" => Some(100.0),
        _ => None,
    }
}

/// True when `value` is a plausible measurement of `metric`.
pub fn valid(metric: &str, value: f64) -> bool {
    max_value(metric).is_some_and(|max| value.is_finite() && (0.0..=max).contains(&value))
}

/// Google's published "good" / "poor" boundaries for each metric's p75.
pub fn rating(metric: &str, p75: f64) -> &'static str {
    let (good, poor) = match metric {
        "LCP" => (2500.0, 4000.0),
        "INP" => (200.0, 500.0),
        _ => (0.1, 0.25),
    };
    if p75 <= good {
        "good"
    } else if p75 <= poor {
        "needs-improvement"
    } else {
        "poor"
    }
}

/// Rounds a p75 to whole milliseconds, or to four decimals for CLS.
fn round(metric: &str, value: f64) -> f64 {
    if metric == "CLS" {
        (value * 10_000.0).round() / 10_000.0
    } else {
        value.round()
    }
}

/// One metric's summary. `p75` and `rating` are null when samples are insufficient.
pub fn summary(metric: &str, samples: i64, p75: Option<f64>) -> Value {
    let sufficient = samples >= MIN_SAMPLES;
    let p75 = p75.filter(|_| sufficient).map(|v| round(metric, v));
    json!({
        "metric": metric,
        "samples": samples,
        "p75": p75,
        "rating": p75.map(|v| rating(metric, v)),
        "sufficient": sufficient,
    })
}

/// Summaries for all metrics from `(metric, samples, p75)` rows; missing metrics have 0 samples.
pub fn summaries<'a>(rows: impl IntoIterator<Item = (&'a str, i64, Option<f64>)> + Clone) -> Value {
    Value::Array(
        METRICS
            .iter()
            .map(|metric| {
                let found = rows.clone().into_iter().find(|row| row.0 == *metric);
                summary(metric, found.map_or(0, |r| r.1), found.and_then(|r| r.2))
            })
            .collect(),
    )
}
