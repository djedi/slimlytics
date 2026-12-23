//! Opt-in daily briefings and weekly email reports (#145): pure scheduling, composition,
//! privacy redaction for optional AI summaries, signed unsubscribe tokens and an SMTP mailer.
//! Database access, routes and workers live in `app/briefings.rs`.
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use chrono::{DateTime, Datelike, Days, Duration, LocalResult, NaiveDate, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::future::Future;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    Daily,
    Weekly,
}

impl Cadence {
    pub fn as_str(self) -> &'static str {
        match self {
            Cadence::Daily => "daily",
            Cadence::Weekly => "weekly",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "daily" => Some(Cadence::Daily),
            "weekly" => Some(Cadence::Weekly),
            _ => None,
        }
    }
    pub fn days(self) -> u64 {
        match self {
            Cadence::Daily => 1,
            Cadence::Weekly => 7,
        }
    }
    pub(crate) fn noun(self) -> &'static str {
        match self {
            Cadence::Daily => "daily briefing",
            Cadence::Weekly => "weekly report",
        }
    }
}

/// ISO weekday number (1 = Monday … 7 = Sunday).
pub fn weekday_from_iso(value: i16) -> Option<Weekday> {
    (1..=7)
        .contains(&value)
        .then(|| Weekday::try_from((value - 1) as u8).ok())
        .flatten()
}

/// The instant `hour:00` happens on `date` in `tz`. A time skipped by a DST change moves to the
/// first valid quarter hour after it; a time that happens twice uses the first occurrence.
fn local_instant(tz: Tz, date: NaiveDate, hour: u32) -> Option<DateTime<Utc>> {
    let start = date.and_hms_opt(hour.min(23), 0, 0)?;
    (0..=16).find_map(|step| {
        match tz.from_local_datetime(&(start + Duration::minutes(15 * step))) {
            LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
            LocalResult::Ambiguous(first, _) => Some(first.with_timezone(&Utc)),
            LocalResult::None => None,
        }
    })
}

/// The next scheduled send strictly after `after`.
pub fn next_run(
    after: DateTime<Utc>,
    tz: Tz,
    cadence: Cadence,
    hour: u32,
    weekday: Weekday,
) -> DateTime<Utc> {
    let mut date = after.with_timezone(&tz).date_naive();
    for _ in 0..16 {
        if cadence == Cadence::Daily || date.weekday() == weekday {
            if let Some(at) = local_instant(tz, date, hour) {
                if at > after {
                    return at;
                }
            }
        }
        date = date.succ_opt().unwrap_or(date);
    }
    after + Duration::days(1)
}

/// The complete local days a briefing sent at `now` covers: yesterday, or the seven days to it.
pub fn period(now: DateTime<Utc>, tz: Tz, cadence: Cadence) -> (NaiveDate, NaiveDate) {
    let today = now.with_timezone(&tz).date_naive();
    let to = today.checked_sub_days(Days::new(1)).unwrap_or(today);
    let from = to
        .checked_sub_days(Days::new(cadence.days() - 1))
        .unwrap_or(to);
    (from, to)
}

/// One key per subscription and period, so overlapping or repeated runs never send twice.
pub fn period_key(cadence: Cadence, to: NaiveDate) -> String {
    format!("{}:{to}", cadence.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub date: NaiveDate,
    pub page_views: i64,
    pub previous_best: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeoItem {
    pub subject: String,
    pub action: String,
    pub potential_clicks: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SiteDigest {
    pub site_id: Uuid,
    pub name: String,
    pub page_views: i64,
    pub previous_page_views: i64,
    pub visitors: i64,
    pub previous_visitors: i64,
    pub record: Option<Record>,
    pub tracking_issue: Option<String>,
    pub seo: Vec<SeoItem>,
    pub ai_visitors: i64,
    pub previous_ai_visitors: i64,
    /// Whether retained tracking history covers the entire preceding comparison period.
    pub comparison_available: bool,
}

impl Default for SiteDigest {
    fn default() -> Self {
        Self {
            site_id: Uuid::nil(),
            name: String::new(),
            page_views: 0,
            previous_page_views: 0,
            visitors: 0,
            previous_visitors: 0,
            record: None,
            tracking_issue: None,
            seo: vec![],
            ai_visitors: 0,
            previous_ai_visitors: 0,
            comparison_available: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Briefing {
    pub cadence: Cadence,
    pub timezone: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sites: Vec<SiteDigest>,
    /// Member sites beyond the per-email limit.
    pub omitted_sites: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailContent {
    pub subject: String,
    pub text: String,
}

/// Single-line, control-free text for user-provided names and task text.
pub(crate) fn clean(value: &str, max: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.chars().count() > max {
        let mut cut: String = cleaned.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        cleaned
    }
}

pub fn thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 {
        format!("-{out}")
    } else {
        out
    }
}

fn change_percent(now: i64, before: i64) -> Option<f64> {
    (before > 0).then(|| (now - before) as f64 * 100.0 / before as f64)
}

/// "+12%", "-30%", "new" or "no change", against the previous period.
pub fn change_label(now: i64, before: i64) -> String {
    match change_percent(now, before) {
        Some(p) if p.round() == 0.0 => "no change".into(),
        Some(p) => format!("{}{:.0}%", if p > 0.0 { "+" } else { "" }, p),
        None if now > 0 => "new".into(),
        None => "no change".into(),
    }
}

/// The single most useful thing to do next: fix broken tracking, then the largest SEO
/// opportunity, then investigate a large traffic drop.
pub fn top_action(b: &Briefing) -> String {
    if let Some(site) = b.sites.iter().find(|s| s.tracking_issue.is_some()) {
        return format!(
            "Fix tracking on {}: {}",
            clean(&site.name, 80),
            clean(site.tracking_issue.as_deref().unwrap_or_default(), 200)
        );
    }
    let best_seo = b
        .sites
        .iter()
        .flat_map(|s| s.seo.iter().map(move |item| (s, item)))
        .max_by(|a, b| a.1.potential_clicks.total_cmp(&b.1.potential_clicks));
    if let Some((site, item)) = best_seo {
        return format!(
            "{} on {} (\"{}\", about {} more clicks a month).",
            clean(item.action.trim_end_matches('.'), 200),
            clean(&site.name, 80),
            clean(&item.subject, 120),
            thousands(item.potential_clicks.round() as i64)
        );
    }
    let drop = b
        .sites
        .iter()
        .filter(|s| s.comparison_available && s.previous_page_views >= 50)
        .filter_map(|s| change_percent(s.page_views, s.previous_page_views).map(|p| (s, p)))
        .filter(|(_, p)| *p <= -20.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((site, p)) = drop {
        return format!(
            "Find out why page views on {} fell {:.0}% (check recent releases and top referrers).",
            clean(&site.name, 80),
            -p
        );
    }
    "Nothing needs your attention right now.".into()
}

pub(crate) fn period_days(b: &Briefing) -> i64 {
    (b.to - b.from).num_days() + 1
}

pub(crate) fn period_label(b: &Briefing) -> String {
    let fmt = |d: NaiveDate| d.format("%a %-d %b %Y").to_string();
    if b.from == b.to {
        fmt(b.to)
    } else {
        format!("{} – {}", fmt(b.from), fmt(b.to))
    }
}

/// "12 visitors from AI assistants (+200%)", over every site in the briefing.
pub(crate) fn ai_visitors_label(b: &Briefing) -> String {
    let now: i64 = b.sites.iter().map(|s| s.ai_visitors).sum();
    let before: i64 = b.sites.iter().map(|s| s.previous_ai_visitors).sum();
    format!(
        "{} visitors from AI assistants ({})",
        thousands(now),
        if b.sites.iter().all(|s| s.comparison_available) {
            change_label(now, before)
        } else {
            "comparison unavailable".into()
        }
    )
}

/// The deterministic email. Identical input always gives identical text; an optional AI summary
/// is appended (clearly labelled) and never replaces the figures.
pub fn compose(
    b: &Briefing,
    ai_summary: Option<&str>,
    app_url: &str,
    unsubscribe_url: &str,
) -> EmailContent {
    let views: i64 = b.sites.iter().map(|s| s.page_views).sum();
    let previous_views: i64 = b.sites.iter().map(|s| s.previous_page_views).sum();
    let visitors: i64 = b.sites.iter().map(|s| s.visitors).sum();
    let previous_visitors: i64 = b.sites.iter().map(|s| s.previous_visitors).sum();
    let comparisons_available = b.sites.iter().all(|s| s.comparison_available);
    let issues = b
        .sites
        .iter()
        .filter(|s| s.tracking_issue.is_some())
        .count();
    let previous = if b.cadence == Cadence::Daily {
        "previous day".to_owned()
    } else {
        format!("previous {} days", period_days(b))
    };
    let title = match b.cadence {
        Cadence::Daily => "Daily briefing",
        Cadence::Weekly => "Weekly report",
    };
    let mut subject = format!(
        "{title}: {} page views ({}) across {} site{}",
        thousands(views),
        if comparisons_available {
            change_label(views, previous_views)
        } else {
            "comparison unavailable".into()
        },
        b.sites.len(),
        if b.sites.len() == 1 { "" } else { "s" }
    );
    if issues > 0 {
        subject.push_str(&format!(
            " · {issues} tracking issue{}",
            if issues == 1 { "" } else { "s" }
        ));
    }

    let mut t = String::new();
    let mut line = |s: &str| {
        t.push_str(s);
        t.push('\n');
    };
    line(&format!("Slimlytics {}", b.cadence.noun()));
    line(&format!("{} (times in {})", period_label(b), b.timezone));
    line("");
    line("TOP ACTION");
    line(&format!("  {}", top_action(b)));
    line("");
    line("PORTFOLIO");
    line(&format!(
        "  Page views: {} ({} vs {previous})",
        thousands(views),
        if comparisons_available {
            change_label(views, previous_views)
        } else {
            "comparison unavailable".into()
        }
    ));
    line(&format!(
        "  Visitors: {} ({})",
        thousands(visitors),
        if comparisons_available {
            change_label(visitors, previous_visitors)
        } else {
            "comparison unavailable".into()
        }
    ));
    for (i, s) in b.sites.iter().enumerate() {
        line(&format!(
            "  {}. {}: {} views ({}), {} visitors",
            i + 1,
            clean(&s.name, 80),
            thousands(s.page_views),
            if s.comparison_available {
                change_label(s.page_views, s.previous_page_views)
            } else {
                "comparison unavailable".into()
            },
            thousands(s.visitors)
        ));
    }
    if b.omitted_sites > 0 {
        line(&format!(
            "  …and {} more site{} (see Slimlytics).",
            b.omitted_sites,
            if b.omitted_sites == 1 { "" } else { "s" }
        ));
    }
    line("");
    line("RECORDS");
    let records: Vec<_> = b
        .sites
        .iter()
        .filter_map(|s| s.record.as_ref().map(|r| (s, r)))
        .collect();
    if records.is_empty() {
        line("  No new records.");
    }
    for (s, r) in records {
        line(&format!(
            "  {}: best day in a year, {} with {} page views (previous best {}).",
            clean(&s.name, 80),
            r.date.format("%a %-d %b"),
            thousands(r.page_views),
            thousands(r.previous_best)
        ));
    }
    line("");
    line("TRACKING ISSUES");
    if issues == 0 {
        line("  All sites are tracking normally.");
    }
    for s in b.sites.iter() {
        if let Some(issue) = &s.tracking_issue {
            line(&format!("  {}: {}", clean(&s.name, 80), clean(issue, 200)));
        }
    }
    line("");
    line("SEO OPPORTUNITIES");
    let mut seo: Vec<_> = b
        .sites
        .iter()
        .flat_map(|s| s.seo.iter().map(move |item| (s, item)))
        .collect();
    seo.sort_by(|a, b| b.1.potential_clicks.total_cmp(&a.1.potential_clicks));
    if seo.is_empty() {
        line("  No open SEO tasks.");
    }
    for (s, item) in seo.into_iter().take(5) {
        line(&format!(
            "  {}: {} (\"{}\", ~{} clicks/month)",
            clean(&s.name, 80),
            clean(&item.action, 200),
            clean(&item.subject, 120),
            thousands(item.potential_clicks.round() as i64)
        ));
    }
    line("");
    line("AI REFERRALS");
    line(&format!("  {}", ai_visitors_label(b)));
    for s in b.sites.iter().filter(|s| s.ai_visitors > 0) {
        line(&format!(
            "  {}: {} ({})",
            clean(&s.name, 80),
            thousands(s.ai_visitors),
            if s.comparison_available {
                change_label(s.ai_visitors, s.previous_ai_visitors)
            } else {
                "comparison unavailable".into()
            }
        ));
    }
    if let Some(summary) = ai_summary.map(clean_summary).filter(|s| !s.is_empty()) {
        line("");
        line("AI SUMMARY (optional; written from aggregate figures only, sites numbered as above)");
        for l in summary.lines() {
            line(&format!("  {l}"));
        }
    }
    line("");
    line(&format!("Open Slimlytics: {app_url}/app"));
    line(&format!("Email settings: {app_url}/account"));
    line(&format!(
        "Unsubscribe from this {}: {unsubscribe_url}",
        b.cadence.noun()
    ));
    EmailContent { subject, text: t }
}

/// What an optional AI summarizer receives: aggregate numbers only, sites as "Site N". No names,
/// domains, paths, queries, dates, emails or identifiers.
pub fn ai_input(b: &Briefing) -> Value {
    json!({
        "cadence": b.cadence.as_str(),
        "days": period_days(b),
        "sites": b.sites.iter().enumerate().map(|(i, s)| json!({
            "label": format!("Site {}", i + 1),
            "pageViews": s.page_views,
            "comparisonAvailable": s.comparison_available,
            "previousPageViews": s.comparison_available.then_some(s.previous_page_views),
            "visitors": s.visitors,
            "previousVisitors": s.comparison_available.then_some(s.previous_visitors),
            "newRecord": s.record.is_some(),
            "trackingIssue": s.tracking_issue.is_some(),
            "seoOpportunities": s.seo.len(),
            "seoPotentialClicks": s.seo.iter().map(|i| i.potential_clicks.round()).sum::<f64>(),
            "aiAssistantVisitors": s.ai_visitors,
            "previousAiAssistantVisitors": s.comparison_available.then_some(s.previous_ai_visitors),
        })).collect::<Vec<_>>(),
    })
}

/// Plain text, at most 1,200 characters and 12 lines.
pub fn clean_summary(value: &str) -> String {
    value
        .lines()
        .map(|l| clean(l, 300))
        .filter(|l| !l.is_empty())
        .take(12)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(1200)
        .collect()
}

/// Writes a short summary from [`ai_input`]. Implemented by [`HttpSummarizer`].
pub trait Summarizer {
    fn summarize(&self, input: &Value) -> impl Future<Output = Result<String, String>> + Send;
}

/// No AI service configured: briefings stay deterministic.
pub struct NoSummarizer;

impl Summarizer for NoSummarizer {
    async fn summarize(&self, _: &Value) -> Result<String, String> {
        Err("no AI summarizer configured".into())
    }
}

impl<S: Summarizer + Sync> Summarizer for Option<S> {
    async fn summarize(&self, input: &Value) -> Result<String, String> {
        match self {
            Some(inner) => inner.summarize(input).await,
            None => Err("no AI summarizer configured".into()),
        }
    }
}

/// POSTs `{"input": …}` to an operator-configured HTTPS endpoint and reads `{"summary": "…"}`.
pub struct HttpSummarizer {
    pub url: String,
    pub token: Option<String>,
}

impl HttpSummarizer {
    pub fn new(url: &str, token: Option<String>) -> Result<Self, String> {
        let parsed = url::Url::parse(url).map_err(|_| "BRIEFING_AI_URL is not a URL")?;
        let loopback = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if parsed.scheme() != "https" && !(parsed.scheme() == "http" && loopback) {
            return Err("BRIEFING_AI_URL must use https (http only on loopback)".into());
        }
        Ok(Self {
            url: url.into(),
            token,
        })
    }
}

impl Summarizer for HttpSummarizer {
    async fn summarize(&self, input: &Value) -> Result<String, String> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "AI client unavailable")?;
        let mut request = client.post(&self.url).json(&json!({ "input": input }));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|_| "AI request failed")?;
        if !response.status().is_success() {
            return Err(format!(
                "AI service returned HTTP {}",
                response.status().as_u16()
            ));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|_| "AI response was not JSON")?;
        body["summary"]
            .as_str()
            .map(clean_summary)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "AI response had no summary".into())
    }
}

fn token_mac(secret: &[u8], subscription: Uuid) -> [u8; 16] {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("valid HMAC key");
    mac.update(b"slimlytics-briefing-unsubscribe|");
    mac.update(subscription.as_bytes());
    let full = mac.finalize().into_bytes();
    let mut out = [0u8; 16];
    out.copy_from_slice(&full[..16]);
    out
}

/// A signed, non-guessable token naming one subscription; it can only turn that email off.
pub fn unsubscribe_token(secret: &[u8], subscription: Uuid) -> String {
    format!(
        "{}.{}",
        subscription.simple(),
        URL_SAFE_NO_PAD.encode(token_mac(secret, subscription))
    )
}

pub fn verify_unsubscribe_token(secret: &[u8], token: &str) -> Option<Uuid> {
    let (id, mac) = token.split_once('.')?;
    let id = Uuid::try_parse(id).ok()?;
    let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
    bool::from(mac.as_slice().ct_eq(&token_mac(secret, id))).then_some(id)
}

/// An image shown inside an HTML email, referenced by its Content-ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImage {
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingEmail {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub unsubscribe_url: String,
    pub message_id: String,
    /// Sender display name for client reports (#161); `None` is "Slimlytics".
    pub from_name: Option<String>,
    /// An HTML alternative to `text`, for branded client reports.
    pub html: Option<String>,
    /// The brand logo `html` refers to.
    pub logo: Option<InlineImage>,
}

/// A conservative address check that also rules out header and SMTP command injection.
pub fn valid_address(value: &str) -> bool {
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    value.len() <= 254
        && !local.is_empty()
        && !local.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && value.chars().all(|c| {
            c.is_ascii_graphic()
                && !matches!(c, '<' | '>' | '(' | ')' | ',' | ';' | ':' | '"' | '\\')
        })
}

/// RFC 2047 encoded words of at most 75 characters each.
fn encoded_words(value: &str) -> Vec<String> {
    let mut words = vec![];
    let mut remaining = value;
    while !remaining.is_empty() {
        let end = remaining.floor_char_boundary(39);
        words.push(format!(
            "=?utf-8?B?{}?=",
            STANDARD.encode(&remaining[..end])
        ));
        remaining = &remaining[end..];
    }
    words
}

fn base64_lines(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in STANDARD.encode(bytes).as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

/// Every part is base64, so these boundaries can never occur inside one.
const ALTERNATIVE: &str = "=_alternative";
const RELATED: &str = "=_related";

/// The text part, then the HTML part together with its inline logo.
fn multipart_body(text: &str, html: &str, logo: Option<&InlineImage>) -> String {
    let part = |headers: &str, body: &[u8]| {
        format!(
            "{headers}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
            base64_lines(body)
        )
    };
    let mut out = format!(
        "--{ALTERNATIVE}\r\n{}--{ALTERNATIVE}\r\n\
         Content-Type: multipart/related; boundary=\"{RELATED}\"\r\n\r\n--{RELATED}\r\n{}",
        part("Content-Type: text/plain; charset=utf-8", text.as_bytes()),
        part("Content-Type: text/html; charset=utf-8", html.as_bytes()),
    );
    if let Some(logo) = logo {
        let headers = format!(
            "Content-Type: {}\r\nContent-ID: <{}>\r\nContent-Disposition: inline",
            clean(&logo.content_type, 40),
            crate::branding::LOGO_CID
        );
        out.push_str(&format!("--{RELATED}\r\n{}", part(&headers, &logo.body)));
    }
    out.push_str(&format!("--{RELATED}--\r\n--{ALTERNATIVE}--\r\n"));
    out
}

/// RFC 5322 message: UTF-8 text/plain (plus HTML for client reports), base64 bodies, one-click
/// unsubscribe (RFC 8058).
pub fn render_message(from: &str, email: &OutgoingEmail, date: DateTime<Utc>) -> String {
    let sender = email
        .from_name
        .as_deref()
        .map(|name| encoded_words(&clean(name, 80)).join(" "))
        .unwrap_or_else(|| "Slimlytics".into());
    let (content_type, encoding) = if email.html.is_some() {
        (
            format!("multipart/alternative; boundary=\"{ALTERNATIVE}\""),
            "7bit",
        )
    } else {
        ("text/plain; charset=utf-8".into(), "base64")
    };
    let mut out = String::new();
    for (name, value) in [
        ("From", format!("{sender} <{from}>")),
        ("To", format!("<{}>", email.to)),
        ("Date", date.to_rfc2822()),
        ("Message-ID", format!("<{}>", email.message_id)),
        ("MIME-Version", "1.0".into()),
        ("Content-Type", content_type),
        ("Content-Transfer-Encoding", encoding.into()),
        ("Auto-Submitted", "auto-generated".into()),
        ("List-Unsubscribe", format!("<{}>", email.unsubscribe_url)),
        ("List-Unsubscribe-Post", "List-Unsubscribe=One-Click".into()),
    ] {
        if email.unsubscribe_url.is_empty() && name.starts_with("List-") {
            continue;
        }
        out.push_str(&format!("{name}: {}\r\n", clean(&value, 2000)));
    }
    // Leave room for the field name and RFC 2047 delimiters on the first line.
    let subject = clean(&email.subject, 200);
    out.push_str("Subject:");
    for word in encoded_words(&subject) {
        out.push_str(&format!(" {word}\r\n"));
    }
    if subject.is_empty() {
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    match &email.html {
        Some(html) => out.push_str(&multipart_body(&email.text, html, email.logo.as_ref())),
        None => out.push_str(&base64_lines(email.text.as_bytes())),
    }
    out
}

/// Sends one email. Implemented by [`SmtpMailer`]; tests use a local mail sink.
pub trait Mailer {
    fn send(&self, email: &OutgoingEmail) -> impl Future<Output = Result<(), String>> + Send;
}

#[derive(Clone, PartialEq, Eq)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    /// Implicit TLS (`smtps://`, normally port 465).
    pub tls: bool,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: String,
}

impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("username", &self.username.as_ref().map(|_| "…"))
            .finish_non_exhaustive()
    }
}

impl SmtpConfig {
    /// `smtp://host:25` (plain; for a local relay or mail sink) or
    /// `smtps://user:password@host:465`. Credentials are refused over plain SMTP to a non-loopback
    /// host, so a password is never sent in clear text over the network.
    pub fn parse(url: &str, from: &str) -> Result<Self, String> {
        let parsed = url::Url::parse(url).map_err(|_| "SMTP_URL is not a URL".to_owned())?;
        let tls = match parsed.scheme() {
            "smtp" => false,
            "smtps" => true,
            _ => return Err("SMTP_URL must start with smtp:// or smtps://".into()),
        };
        let host = parsed
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or("SMTP_URL needs a host")?
            .trim_matches(['[', ']'])
            .to_owned();
        let port = parsed.port().unwrap_or(if tls { 465 } else { 25 });
        let decode = |v: &str| {
            percent_encoding::percent_decode_str(v)
                .decode_utf8_lossy()
                .into_owned()
        };
        let username = (!parsed.username().is_empty()).then(|| decode(parsed.username()));
        let password = parsed.password().map(decode);
        let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1");
        if !tls && !loopback && (username.is_some() || password.is_some()) {
            return Err("SMTP credentials require smtps:// (or a loopback relay)".into());
        }
        if !valid_address(from) {
            return Err("EMAIL_FROM must be a plain email address".into());
        }
        Ok(Self {
            host,
            port,
            tls,
            username,
            password,
            from: from.into(),
        })
    }
}

pub struct SmtpMailer {
    pub config: SmtpConfig,
}

async fn reply<R: AsyncBufReadExt + Unpin>(reader: &mut R, expect: &[u16]) -> Result<(), String> {
    let mut code = 0;
    loop {
        let mut line = String::new();
        if reader
            .read_line(&mut line)
            .await
            .map_err(|_| "SMTP connection lost")?
            == 0
        {
            return Err("SMTP connection closed".into());
        }
        code = line.get(..3).and_then(|c| c.parse().ok()).unwrap_or(code);
        if line.as_bytes().get(3) != Some(&b'-') {
            break;
        }
    }
    if expect.contains(&code) {
        Ok(())
    } else {
        Err(format!("SMTP server replied {code}"))
    }
}

/// One SMTP transaction over an established stream.
pub async fn smtp_send<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    config: &SmtpConfig,
    email: &OutgoingEmail,
    date: DateTime<Utc>,
) -> Result<(), String> {
    if !valid_address(&email.to) {
        return Err("invalid recipient address".into());
    }
    let mut stream = BufReader::new(stream);
    macro_rules! cmd {
        ($line:expr, $expect:expr) => {{
            stream
                .get_mut()
                .write_all(format!("{}\r\n", $line).as_bytes())
                .await
                .map_err(|_| "SMTP write failed")?;
            reply(&mut stream, $expect).await?;
        }};
    }
    reply(&mut stream, &[220]).await?;
    cmd!("EHLO slimlytics.localhost", &[250]);
    if let Some(user) = &config.username {
        let pass = config.password.clone().unwrap_or_default();
        let auth = STANDARD.encode(format!("\0{user}\0{pass}"));
        cmd!(format!("AUTH PLAIN {auth}"), &[235]);
    }
    cmd!(format!("MAIL FROM:<{}>", config.from), &[250]);
    cmd!(format!("RCPT TO:<{}>", email.to), &[250, 251]);
    cmd!("DATA", &[354]);
    let message = render_message(&config.from, email, date);
    // Dot-stuffing (RFC 5321 §4.5.2); the body is base64 so this only guards headers.
    let stuffed = message.replace("\r\n.", "\r\n..");
    cmd!(format!("{stuffed}."), &[250]);
    let _ = stream.get_mut().write_all(b"QUIT\r\n").await;
    Ok(())
}

impl Mailer for SmtpMailer {
    async fn send(&self, email: &OutgoingEmail) -> Result<(), String> {
        let c = &self.config;
        let work = async {
            let tcp = tokio::net::TcpStream::connect((c.host.as_str(), c.port))
                .await
                .map_err(|_| "could not connect to the SMTP server".to_owned())?;
            if c.tls {
                use tokio_rustls::rustls;
                let roots = rustls::RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                let tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
                    rustls::crypto::ring::default_provider(),
                ))
                .with_safe_default_protocol_versions()
                .map_err(|_| "TLS unavailable")?
                .with_root_certificates(roots)
                .with_no_client_auth();
                let name = rustls::pki_types::ServerName::try_from(c.host.clone())
                    .map_err(|_| "invalid SMTP host name")?;
                let stream = tokio_rustls::TlsConnector::from(std::sync::Arc::new(tls))
                    .connect(name, tcp)
                    .await
                    .map_err(|_| "SMTP TLS handshake failed".to_owned())?;
                smtp_send(stream, c, email, Utc::now()).await
            } else {
                smtp_send(tcp, c, email, Utc::now()).await
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(30), work)
            .await
            .map_err(|_| "SMTP timed out".to_owned())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn daily_runs_at_local_hour() {
        let tz: Tz = "America/Denver".parse().unwrap();
        // 2026-12-21 07:00 MST = 14:00Z; at 08:00 local the next run is 15:00Z the same day.
        assert_eq!(
            next_run(
                utc("2026-12-21T14:00:00Z"),
                tz,
                Cadence::Daily,
                8,
                Weekday::Mon
            ),
            utc("2026-12-21T15:00:00Z")
        );
        // Exactly at the run time, the next one is tomorrow.
        assert_eq!(
            next_run(
                utc("2026-12-21T15:00:00Z"),
                tz,
                Cadence::Daily,
                8,
                Weekday::Mon
            ),
            utc("2026-12-22T15:00:00Z")
        );
    }

    #[test]
    fn dst_spring_forward_and_fall_back() {
        let tz: Tz = "America/Denver".parse().unwrap();
        // 2026-03-08: 02:00 local does not exist; send at 03:00 MDT (09:00Z) instead.
        assert_eq!(
            next_run(
                utc("2026-03-08T07:00:00Z"),
                tz,
                Cadence::Daily,
                2,
                Weekday::Mon
            ),
            utc("2026-03-08T09:00:00Z")
        );
        // 08:00 local keeps its wall-clock time across the change (15:00Z -> 14:00Z).
        assert_eq!(
            next_run(
                utc("2026-03-07T15:00:00Z"),
                tz,
                Cadence::Daily,
                8,
                Weekday::Mon
            ),
            utc("2026-03-08T14:00:00Z")
        );
        // 2026-11-01: 01:00 local happens twice; send once, at the first (07:00Z).
        let first = next_run(
            utc("2026-11-01T05:00:00Z"),
            tz,
            Cadence::Daily,
            1,
            Weekday::Mon,
        );
        assert_eq!(first, utc("2026-11-01T07:00:00Z"));
        assert_eq!(
            next_run(first, tz, Cadence::Daily, 1, Weekday::Mon),
            utc("2026-11-02T08:00:00Z")
        );
        // Southern hemisphere: Sydney springs forward 2026-10-04 02:00 -> 03:00.
        let sydney: Tz = "Australia/Sydney".parse().unwrap();
        assert_eq!(
            next_run(
                utc("2026-10-03T12:00:00Z"),
                sydney,
                Cadence::Daily,
                2,
                Weekday::Mon
            ),
            utc("2026-10-03T16:00:00Z")
        );
    }

    #[test]
    fn weekly_runs_on_chosen_weekday() {
        let tz: Tz = "Europe/Berlin".parse().unwrap();
        // Monday 2026-12-21 10:00Z (11:00 local) is past 09:00, so the next Monday.
        assert_eq!(
            next_run(
                utc("2026-12-21T10:00:00Z"),
                tz,
                Cadence::Weekly,
                9,
                Weekday::Mon
            ),
            utc("2026-12-28T08:00:00Z")
        );
        assert_eq!(
            next_run(
                utc("2026-12-21T10:00:00Z"),
                tz,
                Cadence::Weekly,
                9,
                Weekday::Fri
            ),
            utc("2026-12-25T08:00:00Z")
        );
        assert_eq!(weekday_from_iso(1), Some(Weekday::Mon));
        assert_eq!(weekday_from_iso(7), Some(Weekday::Sun));
        assert_eq!(weekday_from_iso(0), None);
    }

    #[test]
    fn periods_cover_complete_local_days() {
        let tz: Tz = "Pacific/Auckland".parse().unwrap();
        // 2026-12-21 20:00Z is 09:00 on the 22nd in Auckland.
        let now = utc("2026-12-21T20:00:00Z");
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(
            period(now, tz, Cadence::Daily),
            (d("2026-12-21"), d("2026-12-21"))
        );
        assert_eq!(
            period(now, tz, Cadence::Weekly),
            (d("2026-12-15"), d("2026-12-21"))
        );
        assert_eq!(
            period_key(Cadence::Weekly, d("2026-12-21")),
            "weekly:2026-12-21"
        );
    }

    fn sample() -> Briefing {
        Briefing {
            cadence: Cadence::Weekly,
            timezone: "UTC".into(),
            from: "2026-12-14".parse().unwrap(),
            to: "2026-12-20".parse().unwrap(),
            sites: vec![
                SiteDigest {
                    name: "Alpha Shop".into(),
                    page_views: 1200,
                    previous_page_views: 1000,
                    visitors: 400,
                    previous_visitors: 380,
                    record: Some(Record {
                        date: "2026-12-18".parse().unwrap(),
                        page_views: 300,
                        previous_best: 250,
                    }),
                    seo: vec![SeoItem {
                        subject: "/pricing".into(),
                        action: "Improve the title and description".into(),
                        potential_clicks: 42.4,
                    }],
                    ai_visitors: 12,
                    previous_ai_visitors: 4,
                    ..Default::default()
                },
                SiteDigest {
                    name: "Beta\r\nBcc: evil@example.test".into(),
                    page_views: 100,
                    previous_page_views: 300,
                    visitors: 50,
                    previous_visitors: 90,
                    ..Default::default()
                },
            ],
            omitted_sites: 0,
        }
    }

    #[test]
    fn composes_deterministic_sections() {
        let b = sample();
        let a = compose(
            &b,
            None,
            "https://app.example.test",
            "https://u.example.test/x",
        );
        assert_eq!(
            a,
            compose(
                &b,
                None,
                "https://app.example.test",
                "https://u.example.test/x"
            )
        );
        assert_eq!(
            a.subject,
            "Weekly report: 1,300 page views (no change) across 2 sites"
        );
        for needle in [
            "TOP ACTION",
            "Improve the title and description on Alpha Shop (\"/pricing\", about 42 more clicks a month).",
            "1. Alpha Shop: 1,200 views (+20%), 400 visitors",
            "best day in a year, Fri 18 Dec with 300 page views (previous best 250)",
            "All sites are tracking normally.",
            "12 visitors from AI assistants (+200%)",
            "Unsubscribe from this weekly report: https://u.example.test/x",
        ] {
            assert!(a.text.contains(needle), "missing {needle:?} in\n{}", a.text);
        }
        // User-provided names cannot inject lines.
        assert!(a
            .text
            .contains("2. Beta Bcc: evil@example.test: 100 views (-67%)"));
        assert!(!a.text.contains("AI SUMMARY"));
    }

    #[test]
    fn weekly_comparison_matches_inclusive_window() {
        let mut b = sample();
        for days in [6, 7, 8] {
            b.from = b.to - Duration::days(days - 1);
            let text = compose(&b, None, "a", "u").text;
            assert!(
                text.contains(&format!("vs previous {days} days)")),
                "{text}"
            );
            assert_eq!(ai_input(&b)["days"], days);
        }
    }

    #[test]
    fn unavailable_history_does_not_create_comparisons() {
        let mut b = sample();
        b.sites[0].comparison_available = false;
        b.sites[0].previous_page_views = 0;
        b.sites[0].previous_visitors = 0;
        b.sites[0].previous_ai_visitors = 0;
        b.sites[1].comparison_available = false;
        b.sites[1].previous_page_views = 10_000;
        b.sites[1].previous_visitors = 10_000;
        b.sites[1].previous_ai_visitors = 10_000;
        b.sites[0].seo.clear();

        let content = compose(&b, None, "a", "u");
        assert!(
            content.subject.contains("comparison unavailable"),
            "{}",
            content.subject
        );
        assert!(
            content
                .text
                .contains("Page views: 1,300 (comparison unavailable vs previous 7 days)"),
            "{}",
            content.text
        );
        assert!(
            content
                .text
                .contains("Visitors: 450 (comparison unavailable)"),
            "{}",
            content.text
        );
        assert!(
            content
                .text
                .contains("1. Alpha Shop: 1,200 views (comparison unavailable), 400 visitors"),
            "{}",
            content.text
        );
        assert!(
            content
                .text
                .contains("12 visitors from AI assistants (comparison unavailable)"),
            "{}",
            content.text
        );
        assert_eq!(top_action(&b), "Nothing needs your attention right now.");

        let input = ai_input(&b);
        assert_eq!(input["sites"][0]["comparisonAvailable"], false);
        assert!(input["sites"][0]["previousPageViews"].is_null());
        assert!(input["sites"][0]["previousVisitors"].is_null());
        assert!(input["sites"][0]["previousAiAssistantVisitors"].is_null());
    }

    #[test]
    fn top_action_prefers_tracking_then_seo_then_drops() {
        let mut b = sample();
        b.sites[1].tracking_issue = Some("No events for 3 days".into());
        assert_eq!(
            top_action(&b),
            "Fix tracking on Beta Bcc: evil@example.test: No events for 3 days"
        );
        let content = compose(&b, None, "a", "u");
        assert!(
            content.subject.ends_with(" · 1 tracking issue"),
            "{}",
            content.subject
        );
        b.sites[1].tracking_issue = None;
        b.sites[0].seo.clear();
        assert!(top_action(&b).starts_with("Find out why page views on Beta"));
        b.sites[1].page_views = 290;
        assert_eq!(top_action(&b), "Nothing needs your attention right now.");
    }

    #[test]
    fn ai_input_has_no_private_data_and_summary_is_appended() {
        let b = sample();
        let input = ai_input(&b).to_string();
        for private in [
            "Alpha",
            "Beta",
            "/pricing",
            "example.test",
            "Improve",
            "2026",
        ] {
            assert!(!input.contains(private), "{private} leaked: {input}");
        }
        assert!(input.contains("\"label\":\"Site 1\""), "{input}");
        let text = compose(&b, Some("Site 1 grew.\u{7}\nSite 2 fell."), "a", "u").text;
        assert!(text.contains("AI SUMMARY"));
        assert!(text.contains("  Site 1 grew.\n  Site 2 fell.\n"), "{text}");
        assert_eq!(clean_summary(&"x".repeat(5000)).chars().count(), 300);
    }

    #[test]
    fn unsubscribe_tokens_are_signed() {
        let secret = Uuid::new_v4().as_bytes().repeat(2);
        let id = Uuid::new_v4();
        let token = unsubscribe_token(&secret, id);
        assert_eq!(verify_unsubscribe_token(&secret, &token), Some(id));
        let other = unsubscribe_token(&secret, Uuid::new_v4());
        let forged = format!("{}.{}", id.simple(), other.split_once('.').unwrap().1);
        assert_eq!(verify_unsubscribe_token(&secret, &forged), None);
        assert_eq!(
            verify_unsubscribe_token(&Uuid::new_v4().as_bytes().repeat(2), &token),
            None
        );
        assert_eq!(verify_unsubscribe_token(&secret, "garbage"), None);
    }

    #[test]
    fn smtp_config_refuses_clear_text_credentials() {
        assert!(SmtpConfig::parse("smtp://mail.example.test:25", "r@example.test").is_ok());
        assert!(SmtpConfig::parse("smtp://u:p@mail.example.test:587", "r@example.test").is_err());
        assert!(SmtpConfig::parse("smtp://u:p@127.0.0.1:1025", "r@example.test").is_ok());
        let c =
            SmtpConfig::parse("smtps://u%40x:p%2Fq@mail.example.test", "r@example.test").unwrap();
        assert_eq!((c.port, c.tls), (465, true));
        assert_eq!(c.username.as_deref(), Some("u@x"));
        assert_eq!(c.password.as_deref(), Some("p/q"));
        assert!(!format!("{c:?}").contains("p/q"));
        assert!(SmtpConfig::parse("http://mail.example.test", "r@example.test").is_err());
        assert!(SmtpConfig::parse("smtp://mail.example.test", "bad\r\naddress").is_err());
        assert!(!valid_address("a@b.test>\r\nRCPT TO:<x@y.test"));
    }

    /// A minimal in-process mail sink speaking enough SMTP for one message.
    async fn sink(reject_rcpt: bool) -> (u16, tokio::task::JoinHandle<(Vec<String>, String)>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (read, mut write) = socket.into_split();
            let mut read = BufReader::new(read);
            write.write_all(b"220 sink ready\r\n").await.unwrap();
            let (mut commands, mut data) = (vec![], String::new());
            let mut line = String::new();
            loop {
                line.clear();
                if read.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let cmd = line.trim_end().to_owned();
                commands.push(cmd.clone());
                let response: &[u8] = if cmd.starts_with("EHLO") {
                    b"250-sink\r\n250 AUTH PLAIN\r\n"
                } else if cmd.starts_with("RCPT") && reject_rcpt {
                    b"554 rejected\r\n"
                } else if cmd == "DATA" {
                    write.write_all(b"354 go\r\n").await.unwrap();
                    loop {
                        line.clear();
                        read.read_line(&mut line).await.unwrap();
                        if line == ".\r\n" {
                            break;
                        }
                        data.push_str(&line);
                    }
                    b"250 queued\r\n"
                } else if cmd == "QUIT" {
                    write.write_all(b"221 bye\r\n").await.unwrap();
                    break;
                } else {
                    b"250 ok\r\n"
                };
                write.write_all(response).await.unwrap();
            }
            (commands, data)
        });
        (port, handle)
    }

    #[test]
    fn smtp_userinfo_preserves_literals() {
        let config = SmtpConfig::parse(
            "smtps://reports+prod:a+b&c%40d@example.test",
            "a@example.test",
        )
        .unwrap();
        assert_eq!(config.username.as_deref(), Some("reports+prod"));
        assert_eq!(config.password.as_deref(), Some("a+b&c@d"));
    }

    #[test]
    fn smtp_subject_folds_on_character_boundaries() {
        let mut mail = outgoing();
        mail.subject = "Weekly report · 平均📈".repeat(6);
        let message = render_message("a@example.test", &mail, Utc::now());
        let mut decoded = String::new();
        for line in message
            .lines()
            .skip_while(|l| !l.starts_with("Subject: "))
            .take_while(|l| l.starts_with("Subject: ") || l.starts_with(' '))
        {
            assert!(line.len() <= 76);
            let word = line.split_whitespace().last().unwrap();
            let payload = word
                .strip_prefix("=?utf-8?B?")
                .unwrap()
                .strip_suffix("?=")
                .unwrap();
            decoded.push_str(&String::from_utf8(STANDARD.decode(payload).unwrap()).unwrap());
        }
        assert_eq!(decoded, mail.subject);
    }

    fn outgoing() -> OutgoingEmail {
        OutgoingEmail {
            to: format!("{}@example.test", Uuid::new_v4().simple()),
            subject: "Daily briefing: 1 page view".into(),
            text: ".hidden\nRésumé line\n".into(),
            unsubscribe_url: "https://app.example.test/api/briefings/unsubscribe?token=t".into(),
            message_id: format!("{}@slimlytics", Uuid::new_v4()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn delivers_to_a_mail_sink() {
        let (port, handle) = sink(false).await;
        let from = "reports@example.test";
        let mailer = SmtpMailer {
            config: SmtpConfig::parse(&format!("smtp://127.0.0.1:{port}"), from).unwrap(),
        };
        let email = outgoing();
        mailer.send(&email).await.unwrap();
        let (commands, data) = handle.await.unwrap();
        assert!(
            commands.contains(&format!("MAIL FROM:<{from}>")),
            "{commands:?}"
        );
        assert!(
            commands.contains(&format!("RCPT TO:<{}>", email.to)),
            "{commands:?}"
        );
        assert!(data.contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"));
        assert!(data.contains(&format!(
            "List-Unsubscribe: <{}>\r\n",
            email.unsubscribe_url
        )));
        let body: String = data
            .split("\r\n\r\n")
            .nth(1)
            .unwrap()
            .split("\r\n")
            .collect();
        let decoded = String::from_utf8(STANDARD.decode(body).unwrap()).unwrap();
        assert_eq!(decoded, email.text);
    }

    #[tokio::test]
    async fn reports_smtp_rejections() {
        let (port, _handle) = sink(true).await;
        let mailer = SmtpMailer {
            config: SmtpConfig::parse(&format!("smtp://127.0.0.1:{port}"), "r@example.test")
                .unwrap(),
        };
        assert_eq!(
            mailer.send(&outgoing()).await,
            Err("SMTP server replied 554".into())
        );
    }
}
