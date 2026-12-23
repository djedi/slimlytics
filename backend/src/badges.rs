//! Embeddable traffic milestone badges (#160), a `badge` kind of share link (#147).
//! Pure rules live here: which metric a badge may show, how coarse its value is, and the
//! accessible SVG itself. Routes, revocation and caching are shared with every other share
//! link in `app/shares.rs`; see docs/BADGES.md.
use sha2::{Digest, Sha256};

/// A badge shows exactly one of these totals over the link's trailing range.
pub const BADGE_METRICS: &[&str] = &["visitors", "pageViews", "sessions"];
/// `milestone` (default) shows only the highest threshold reached, e.g. "10K+".
/// `exact` shows the precise total and must be chosen explicitly.
pub const PRECISIONS: &[&str] = &["milestone", "exact"];
pub const DEFAULT_PRECISION: &str = "milestone";
/// Below this no milestone has been reached and the badge says so without a number.
pub const FIRST_MILESTONE: i64 = 100;

/// Validates a badge's metric selection and precision. Badges are images loaded by `<img>`,
/// which cannot send a password, so password-protected badges are rejected outright.
pub fn validate_badge(
    metrics: &[String],
    precision: Option<&str>,
    has_password: bool,
) -> Result<String, String> {
    if metrics.len() != 1 || !BADGE_METRICS.contains(&metrics[0].as_str()) {
        return Err("a badge shows exactly one of visitors, pageViews or sessions".into());
    }
    if has_password {
        return Err("badges are public images and cannot have a password".into());
    }
    validate_precision(precision.unwrap_or(DEFAULT_PRECISION))
}

pub fn validate_precision(precision: &str) -> Result<String, String> {
    if PRECISIONS.contains(&precision) {
        Ok(precision.to_owned())
    } else {
        Err("precision must be milestone or exact".into())
    }
}

/// The largest threshold in 100, 250, 500, 1K, 2.5K, 5K, 10K, … that `total` has reached.
pub fn milestone(total: i64) -> Option<i64> {
    if total < FIRST_MILESTONE {
        return None;
    }
    let mut best = FIRST_MILESTONE;
    let mut base = FIRST_MILESTONE;
    loop {
        for step in [base, base * 5 / 2, base * 5] {
            if step > total {
                return Some(best);
            }
            best = step;
        }
        match base.checked_mul(10) {
            Some(next) if next <= total => base = next,
            _ => return Some(best),
        }
    }
}

/// "100", "2.5K", "10K", "1M", "2.5B".
pub fn compact(value: i64) -> String {
    for (unit, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if value >= unit {
            let tenths = value / (unit / 10);
            return if tenths % 10 == 0 {
                format!("{}{suffix}", tenths / 10)
            } else {
                format!("{}.{}{suffix}", tenths / 10, tenths % 10)
            };
        }
    }
    value.to_string()
}

fn grouped(value: i64) -> String {
    let digits = value.max(0).to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The badge's value text. Milestone badges never reveal the precise total.
pub fn badge_value(total: i64, precision: &str) -> String {
    if precision == "exact" {
        return grouped(total);
    }
    match milestone(total) {
        Some(reached) => format!("{}+", compact(reached)),
        None => format!("under {FIRST_MILESTONE}"),
    }
}

pub fn metric_noun(metric: &str) -> &'static str {
    match metric {
        "pageViews" => "page views",
        "sessions" => "sessions",
        _ => "visitors",
    }
}

/// The label used when the owner leaves the name empty, e.g. "visitors · 30 days".
pub fn default_label(metric: &str, range_days: i32) -> String {
    let unit = if range_days == 1 { "day" } else { "days" };
    format!("{} · {range_days} {unit}", metric_noun(metric))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Approximate rendered width of 11px sans-serif text; `textLength` pins the exact fit.
fn text_width(text: &str) -> u32 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | 'j' | '.' | ',' | ':' | ' ' | '\'' | '|' | '·' => 3.5,
            'm' | 'w' | 'M' | 'W' => 9.5,
            c if c.is_ascii_uppercase() => 7.5,
            _ => 6.5,
        })
        .sum::<f64>()
        .ceil() as u32
}

pub struct BadgeSvg {
    pub svg: String,
    pub etag: String,
}

/// A self-contained, script-free, high-contrast badge. It has `role="img"`, a `<title>` and an
/// `aria-label` carrying the full sentence, and contains only the label, the value and the
/// optional attribution: no site ID, domain, key or other site data.
pub fn render_badge(label: &str, value: &str, metric: &str, attribution: bool) -> BadgeSvg {
    let mut segments = vec![(label.to_owned(), "#334155"), (value.to_owned(), "#047857")];
    if attribution {
        segments.push(("Slimlytics".to_owned(), "#1e293b"));
    }
    let sentence = if attribution {
        format!(
            "{label}: {value} {}. Privacy-first stats by Slimlytics",
            metric_noun(metric)
        )
    } else {
        format!("{label}: {value} {}", metric_noun(metric))
    };
    let mut x = 0;
    let mut rects = String::new();
    let mut texts = String::new();
    for (text, fill) in &segments {
        let inner = text_width(text);
        let width = inner + 12;
        rects.push_str(&format!(
            r#"<rect x="{x}" width="{width}" height="20" fill="{fill}"/>"#
        ));
        texts.push_str(&format!(
            r#"<text x="{}" y="14" textLength="{inner}" lengthAdjust="spacingAndGlyphs">{}</text>"#,
            x + 6,
            escape(text)
        ));
        x += width;
    }
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{x}" height="20" viewBox="0 0 {x} 20" role="img" aria-label="{aria}"><title>{aria}</title><clipPath id="r"><rect width="{x}" height="20" rx="3"/></clipPath><g clip-path="url(#r)">{rects}</g><g fill="#fff" font-family="Verdana,DejaVu Sans,Arial,sans-serif" font-size="11" aria-hidden="true">{texts}</g></svg>"##,
        aria = escape(&sentence),
    );
    let etag = format!(
        "\"{}\"",
        Sha256::digest(svg.as_bytes())
            .iter()
            .take(12)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    BadgeSvg { svg, etag }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(metric: &str) -> Vec<String> {
        vec![metric.to_owned()]
    }

    #[test]
    fn milestones_round_down_to_thresholds() {
        assert_eq!(milestone(0), None);
        assert_eq!(milestone(99), None);
        assert_eq!(milestone(100), Some(100));
        assert_eq!(milestone(249), Some(100));
        assert_eq!(milestone(250), Some(250));
        assert_eq!(milestone(999), Some(500));
        assert_eq!(milestone(12_345), Some(10_000));
        assert_eq!(milestone(26_000), Some(25_000));
        assert_eq!(milestone(4_999_999), Some(2_500_000));
        assert_eq!(milestone(i64::MAX), Some(5_000_000_000_000_000_000));
    }

    #[test]
    fn milestone_values_hide_precise_totals_unless_exact_is_chosen() {
        assert_eq!(badge_value(12_345, "milestone"), "10K+");
        assert_eq!(badge_value(2_600, "milestone"), "2.5K+");
        assert_eq!(badge_value(1_250_000, "milestone"), "1M+");
        assert_eq!(badge_value(42, "milestone"), "under 100");
        assert_eq!(badge_value(12_345, "exact"), "12,345");
        assert_eq!(badge_value(7, "exact"), "7");
        assert_eq!(badge_value(i64::MAX, "milestone"), "5000000000B+");
        assert!(!badge_value(12_345, "milestone").contains("12"));
    }

    #[test]
    fn badges_need_one_public_total_and_no_password() {
        assert_eq!(
            validate_badge(&one("visitors"), None, false).unwrap(),
            "milestone"
        );
        assert_eq!(
            validate_badge(&one("sessions"), Some("exact"), false).unwrap(),
            "exact"
        );
        assert!(validate_badge(&one("pages"), None, false).is_err());
        assert!(validate_badge(&one("bounceRate"), None, false).is_err());
        assert!(validate_badge(&[], None, false).is_err());
        assert!(validate_badge(&[one("visitors"), one("sessions")].concat(), None, false).is_err());
        assert!(validate_badge(&one("visitors"), None, true).is_err());
        assert!(validate_badge(&one("visitors"), Some("precise"), false).is_err());
    }

    #[test]
    fn default_labels_name_the_metric_and_range() {
        assert_eq!(default_label("pageViews", 30), "page views · 30 days");
        assert_eq!(default_label("visitors", 1), "visitors · 1 day");
    }

    #[test]
    fn svg_is_accessible_escaped_and_attributable() {
        let badge = render_badge("<b>\"Q4\" & co</b>", "10K+", "visitors", true);
        let svg = &badge.svg;
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains(r#"role="img""#));
        assert!(svg.contains("<title>&lt;b&gt;&quot;Q4&quot; &amp; co&lt;/b&gt;: 10K+ visitors. Privacy-first stats by Slimlytics</title>"));
        assert!(svg.contains(">Slimlytics</text>"));
        assert!(!svg.contains("<b>"));
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("href"), "no external references");
        let plain = render_badge("visitors · 28 days", "10K+", "visitors", false);
        assert!(!plain.svg.contains("Slimlytics"));
        assert_ne!(plain.etag, badge.etag);
        assert_eq!(
            plain.etag,
            render_badge("visitors · 28 days", "10K+", "visitors", false).etag
        );
        assert!(plain.etag.starts_with('"') && plain.etag.ends_with('"'));
    }
}
