//! Installation verification and continuous tracking-health assessment.
//!
//! * [`assess_cadence`] tells a quiet site from an outage by comparing how long the site has been
//!   silent with how many events its own recent traffic predicts for that silence.
//! * [`diagnose_page`] inspects a fetched page and the first-party proxy responses for the common
//!   installation faults (missing or duplicate scripts, key or origin mismatch, CSP, SPA routing,
//!   proxy routes) and confirms ingestion.
//! * [`guarded_get`] fetches only the site's own public hosts, re-validating every redirect hop
//!   and refusing private, loopback and link-local destinations.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CadenceState {
    NoData,
    Healthy,
    Quiet,
    Delayed,
    Outage,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackingCadence {
    pub state: CadenceState,
    pub last_event_at: Option<DateTime<Utc>>,
    pub silent_minutes: Option<i64>,
    pub typical_gap_minutes: Option<i64>,
    pub expected_events: Option<f64>,
    pub window_events: i64,
    pub rejecting: bool,
    pub summary: String,
    pub remedies: Vec<String>,
}

/// Silence predicting fewer events than this is within normal variation.
const QUIET_BELOW_EXPECTED: f64 = 3.0;
/// Silence predicting at least this many events (Poisson P(0) < 0.005%) is treated as an outage.
const OUTAGE_FROM_EXPECTED: f64 = 10.0;
/// Rejections older than this no longer describe the current installation.
const REJECTION_RELEVANCE_HOURS: i64 = 24;

/// Human-readable length of a silence, e.g. "45 min", "3 h", "2 days".
pub fn describe_minutes(minutes: i64) -> String {
    match minutes {
        ..=1 => "1 min".into(),
        2..=119 => format!("{minutes} min"),
        120..=2879 => format!("{} h", minutes / 60),
        _ => format!("{} days", minutes / 1440),
    }
}

/// What to do about the last collection rejection code recorded for the site.
pub fn rejection_remedy(code: &str) -> String {
    match code {
        "origin" => "Events are arriving from a page origin that is not in this site's allowed origins. Add the website's exact origin (scheme and host, for example https://www.example.com) under allowed origins in Settings, or remove the tracker from pages on other domains.".into(),
        "rate_limited" | "server_rate_limited" => "Collection is being rate limited. Check for a loop sending events (for example a custom event fired on every render) or for a duplicated tracker script.".into(),
        "invalid_tracker_version" => "The page runs an unsupported tracker build. Replace the script with the current snippet from Anti-adblock tracking.".into(),
        "invalid_properties" => "Custom event properties were rejected. Send at most the documented number of flat string, number or boolean properties per event.".into(),
        "invalid_privacy_control" => "The tracker sent an invalid privacy signal. Update to the current snippet and do not modify the tracker's privacy fields.".into(),
        _ => "Collection requests were rejected as malformed. Replace custom integrations or modified scripts with the current snippet.".into(),
    }
}

/// Classifies the site's collection health from its own recent cadence: a silence is only
/// alarming when the site's recent traffic predicts events during it.
///
/// `window_events` is the number of accepted events in the trailing `window_minutes`
/// (capped at the site's age by the caller).
pub fn assess_cadence(
    now: DateTime<Utc>,
    last_accepted_at: Option<DateTime<Utc>>,
    window_events: i64,
    window_minutes: i64,
    last_rejected_at: Option<DateTime<Utc>>,
    last_rejection_code: Option<&str>,
) -> TrackingCadence {
    let window_minutes = window_minutes.max(1);
    let window_events = window_events.max(0);
    let rejecting = last_rejected_at.is_some_and(|rejected| {
        last_accepted_at.is_none_or(|accepted| rejected > accepted)
            && now - rejected < chrono::Duration::hours(REJECTION_RELEVANCE_HOURS)
    });
    let typical_gap_minutes = (window_events > 0).then(|| window_minutes / window_events);
    let mut remedies = Vec::new();
    let rejection = rejecting
        .then_some(last_rejection_code)
        .flatten()
        .map(rejection_remedy);

    let Some(last) = last_accepted_at else {
        remedies.push("Add the tracking snippet from Anti-adblock tracking to every page and install the server configuration, then run the installation check.".into());
        remedies.extend(rejection);
        return TrackingCadence {
            state: CadenceState::NoData,
            last_event_at: None,
            silent_minutes: None,
            typical_gap_minutes,
            expected_events: None,
            window_events,
            rejecting,
            summary: if rejecting {
                "No events have been accepted yet, and recent collection requests were rejected."
                    .into()
            } else {
                "No events have been received yet.".into()
            },
            remedies,
        };
    };

    let silent = (now - last).num_minutes().max(0);
    let fractional_minutes = (now - last).num_milliseconds().max(0) as f64 / 60_000.0;
    let expected = window_events as f64 / window_minutes as f64 * fractional_minutes;
    let expected_rounded = (expected * 10.0).round() / 10.0;
    let low_volume = typical_gap_minutes.is_none_or(|gap| gap >= 60);
    let mut state = if window_events == 0 {
        CadenceState::Delayed
    } else if expected < QUIET_BELOW_EXPECTED {
        if low_volume && silent > 60 {
            CadenceState::Quiet
        } else {
            CadenceState::Healthy
        }
    } else if expected < OUTAGE_FROM_EXPECTED {
        CadenceState::Delayed
    } else {
        CadenceState::Outage
    };
    if rejecting && matches!(state, CadenceState::Healthy | CadenceState::Quiet) {
        state = CadenceState::Delayed;
    }

    let ago = if silent == 0 {
        "less than a minute".into()
    } else {
        describe_minutes(silent)
    };
    let summary = match state {
        CadenceState::Healthy => format!("Receiving events normally; the last arrived {ago} ago."),
        CadenceState::Quiet => format!(
            "Quiet, which is normal for this site's traffic: about one event every {}, and the last arrived {ago} ago.",
            describe_minutes(typical_gap_minutes.unwrap_or(window_minutes))
        ),
        CadenceState::Delayed if window_events == 0 => format!(
            "Insufficient retained history to estimate cadence. The last event arrived {ago} ago."
        ),
        CadenceState::Delayed if rejecting => format!(
            "The last event was accepted {ago} ago and collection requests since then were rejected."
        ),
        CadenceState::Delayed => format!(
            "Slower than usual: no events for {ago}, although recent traffic predicts about {expected_rounded}. This may be the start of an outage."
        ),
        CadenceState::Outage => format!(
            "Likely outage: no events for {ago}, although recent traffic predicts about {expected_rounded}."
        ),
        CadenceState::NoData => unreachable!("handled above"),
    };
    remedies.extend(rejection);
    if matches!(state, CadenceState::Delayed | CadenceState::Outage) {
        remedies.extend([
            "Run the installation check to test the script, proxy routes, CSP and keys on the live page.".to_string(),
            "If the website was redeployed recently, confirm the Slimlytics proxy routes are still in its server configuration and SLIMLYTICS_PROXY_KEY is still set.".into(),
            "If the write key was rotated, replace the tag on pages that still embed the old key.".into(),
            "A new consent banner, Content-Security-Policy or tag manager change can stop the script; check the browser console on the live site.".into(),
        ]);
    }
    TrackingCadence {
        state,
        last_event_at: Some(last),
        silent_minutes: Some(silent),
        typical_gap_minutes,
        expected_events: (window_events > 0).then_some(expected_rounded),
        window_events,
        rejecting,
        summary,
        remedies,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCheck {
    pub id: &'static str,
    pub status: CheckStatus,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProbeResponse {
    pub redirected: bool,
    pub truncated: bool,
    pub status: Option<u16>,
    pub content_type: Option<String>,
    pub error: Option<String>,
}

pub struct PageProbe<'a> {
    pub site: &'a Site,

    pub final_url: &'a Url,
    pub html: &'a str,
    pub csp_header: Option<&'a str>,
    pub script: Option<ProbeResponse>,
    pub beacon: Option<ProbeResponse>,
    pub last_accepted_at: Option<DateTime<Utc>>,
    pub now: DateTime<Utc>,
}

/// An event must have arrived this recently for ingestion to count as confirmed.
const INGESTION_CONFIRMED_MINUTES: i64 = 30;

pub fn incomplete_check(id: &'static str) -> InstallCheck {
    check(id, CheckStatus::Warn, "Only part of the response was available; verification is inconclusive.", Some("Inspect the full response in the browser Network panel before changing the installation.".into()))
}

fn check(
    id: &'static str,
    status: CheckStatus,
    summary: impl Into<String>,
    remedy: Option<String>,
) -> InstallCheck {
    InstallCheck {
        id,
        status,
        summary: summary.into(),
        remedy,
    }
}

/// An HTML start tag's attributes (names lower-cased) and, for scripts, its inline text.
#[derive(Debug, Default)]
struct Tag {
    offset: usize,
    attrs: Vec<(String, String)>,
    text: String,
}

impl Tag {
    fn executable(&self) -> bool {
        let kind = self
            .attr("type")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        kind == "module"
            || (self.attr("nomodule").is_none()
                && matches!(
                    kind.as_str(),
                    "" | "text/javascript"
                        | "application/javascript"
                        | "text/ecmascript"
                        | "application/ecmascript"
                ))
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

pub(super) fn tracker_script_text(html: &str) -> String {
    let mut text = String::new();
    for tag in find_tags(html, "script")
        .into_iter()
        .filter(Tag::executable)
    {
        match tag.attr("src") {
            None => text.push_str(&tag.text),
            Some(src) if !src.trim().is_empty() => {
                text.push_str(src);
                for key in ["data-write-key", "data-website-id"] {
                    if tag.attr(key).is_some_and(|v| !v.trim().is_empty()) {
                        text.push('\n');
                        text.push_str(key);
                        text.push('=');
                    }
                }
            }
            _ => continue,
        }
        text.push('\n');
    }
    text.make_ascii_lowercase();
    text
}

fn decode_entities(mut value: &str) -> String {
    // Decode once: &amp;#47; is literal text, not a slash.
    let mut out = String::with_capacity(value.len());
    while let Some((prefix, rest)) = value.split_once('&') {
        out.push_str(prefix);
        value = rest;
        if let Some(number) = rest.strip_prefix('#') {
            let (digits, radix) = match number.strip_prefix(['x', 'X']) {
                Some(hex) => (hex, 16),
                None => (number, 10),
            };
            let len = digits
                .bytes()
                .take_while(|b| (*b as char).is_digit(radix))
                .count();
            if len > 0 {
                let ch = u32::from_str_radix(&digits[..len], radix)
                    .ok()
                    .and_then(char::from_u32);
                out.push(
                    ch.filter(|c| *c != '\0')
                        .unwrap_or(char::REPLACEMENT_CHARACTER),
                );
                value = digits[len..].strip_prefix(';').unwrap_or(&digits[len..]);
                continue;
            }
        }
        let mut decoded = '&';
        for (name, ch) in [
            ("quot;", '"'),
            ("apos;", '\''),
            ("lt;", '<'),
            ("gt;", '>'),
            ("amp;", '&'),
        ] {
            if let Some(tail) = rest.strip_prefix(name) {
                value = tail;
                decoded = ch;
                break;
            }
        }
        out.push(decoded);
    }
    out.push_str(value);
    out
}

/// Finds start tags named `name` with a small tolerant scanner (no script execution and no
/// external parser): enough for the attributes an installation check needs.
fn find_tags(html: &str, name: &str) -> Vec<Tag> {
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();

    let mut tags = Vec::new();
    let mut template_depth = 0usize;
    let mut from = 0;
    while let Some(found) = lower[from..].find('<') {
        let start = from + found;
        if lower[start..].starts_with("<!--") {
            let content = start + 4;
            from = lower[content..]
                .find("-->")
                .map_or(bytes.len(), |end| content + end + 3);
            continue;
        }
        // Templates contain parsed but inert markup. Keep scanning their raw-text
        // elements and comments so literal closing tags cannot end a template.
        if lower[start..].starts_with("</template")
            && bytes
                .get(start + "</template".len())
                .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
        {
            template_depth = template_depth.saturating_sub(1);
            from = start + "</template".len();
            continue;
        }
        if !bytes.get(start + 1).is_some_and(u8::is_ascii_alphabetic) {
            from = start + 1;
            continue;
        }
        let mut at = start + 1;
        while at < bytes.len()
            && !bytes[at].is_ascii_whitespace()
            && !matches!(bytes[at], b'/' | b'>')
        {
            at += 1;
        }
        let element = &lower[start + 1..at];
        from = at;
        if !matches!(
            bytes.get(at),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>')
        ) {
            continue;
        }
        let mut tag = Tag {
            offset: start,
            ..Default::default()
        };
        loop {
            while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') {
                at += 1;
            }
            if at >= bytes.len() || bytes[at] == b'>' {
                at += 1;
                break;
            }
            let start = at;
            while at < bytes.len()
                && !bytes[at].is_ascii_whitespace()
                && !matches!(bytes[at], b'=' | b'>' | b'/')
            {
                at += 1;
            }
            let key = lower[start..at].to_string();
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            let mut value = String::new();
            if bytes.get(at) == Some(&b'=') {
                at += 1;
                while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                    at += 1;
                }
                match bytes.get(at) {
                    Some(quote @ (b'"' | b'\'')) => {
                        let end = html[at + 1..]
                            .find(*quote as char)
                            .map_or(bytes.len(), |end| at + 1 + end);
                        value = html[at + 1..end].to_string();
                        at = (end + 1).min(bytes.len());
                    }
                    _ => {
                        let start = at;
                        while at < bytes.len()
                            && !bytes[at].is_ascii_whitespace()
                            && bytes[at] != b'>'
                        {
                            at += 1;
                        }
                        value = html[start..at].to_string();
                    }
                }
            }
            if !key.is_empty() {
                tag.attrs.push((key, decode_entities(&value)));
            }
        }
        if matches!(
            element,
            "script"
                | "title"
                | "textarea"
                | "style"
                | "noscript"
                | "iframe"
                | "xmp"
                | "noembed"
                | "noframes"
        ) {
            let close = format!("</{element}");
            let start = at.min(bytes.len());
            let end = lower[start..]
                .match_indices(&close)
                .find(|(pos, _)| {
                    bytes
                        .get(start + pos + close.len())
                        .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
                })
                .map(|(pos, _)| pos)
                .map_or(bytes.len(), |end| start + end);
            if element == name {
                tag.text = html[start..end].to_string();
            }
            at = end;
        }
        from = at.min(bytes.len());
        if element == "template" {
            template_depth += 1;
        } else if template_depth == 0 && element == name {
            tags.push(tag);
        }
    }
    tags
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackerKind {
    /// The site's own first-party script path, served through its reverse proxy.
    FirstParty,
    /// The analytics host's `/p/{writeKey}/…` bootstrap, loaded directly.
    Bootstrap,
    /// The standalone tracker with `data-write-key`.
    Direct,
    /// An inline `Slimlytics.init(…)` call.
    Inline,
}

#[derive(Debug)]
struct TrackerTag<'a> {
    kind: TrackerKind,
    tag: &'a Tag,
    /// Where the script is loaded from (the page itself for inline and first-party scripts).
    script_origin: Url,
    /// Where it sends events.
    connect_origin: Url,
    key: Option<String>,
}

fn origin_url(url: &Url) -> Url {
    Url::parse(&url.origin().ascii_serialization()).unwrap_or_else(|_| url.clone())
}

fn tracker_tags<'a>(tags: &'a [Tag], probe: &PageProbe<'_>) -> Vec<TrackerTag<'a>> {
    let page_origin = origin_url(probe.final_url);
    // Base URLs affect browser resolution only, never the outbound fetch allowlist.
    let document_base = find_tags(probe.html, "base")
        .iter()
        .find_map(|tag| tag.attr("href").map(|href| (tag.offset, href)))
        .and_then(|(offset, href)| probe.final_url.join(href).ok().map(|url| (offset, url)))
        .filter(|(_, url)| !matches!(url.scheme(), "data" | "javascript"))
        .filter(|(offset, url)| {
            // base-uri has no default-src fallback. Later meta policies cannot
            // retroactively change the frozen base URL.
            parse_policies(probe.csp_header.unwrap_or_default())
                .into_iter()
                .chain(
                    meta_policies(probe)
                        .take_while(|(pos, _)| pos < offset)
                        .map(|(_, policy)| policy),
                )
                .all(|policy| {
                    directive(&policy, &["base-uri"]).is_none_or(|sources| {
                        sources
                            .iter()
                            .any(|source| source_allows(source, url, probe.final_url))
                    })
                })
        });

    let mut found = Vec::new();
    for tag in tags {
        if !tag.executable() {
            continue;
        }
        let Some(src) = tag.attr("src").filter(|src| !src.trim().is_empty()) else {
            if tag.text.contains("Slimlytics.init") {
                found.push(TrackerTag {
                    kind: TrackerKind::Inline,
                    tag,
                    script_origin: page_origin.clone(),
                    // Inline code can compute its endpoint; never infer it for CSP.
                    connect_origin: page_origin.clone(),
                    key: None,
                });
            }
            continue;
        };
        let base = document_base
            .as_ref()
            .filter(|(offset, _)| *offset < tag.offset)
            .map_or(probe.final_url, |(_, url)| url);
        let Ok(resolved) = base.join(src.trim()) else {
            continue;
        };
        let origin = origin_url(&resolved);
        let segments: Vec<&str> = resolved
            .path_segments()
            .map_or(Vec::new(), Iterator::collect);
        if origin == page_origin && resolved.path() == probe.site.anti_adblock_js_path {
            found.push(TrackerTag {
                kind: TrackerKind::FirstParty,
                tag,
                script_origin: resolved.clone(),
                connect_origin: base
                    .join(&probe.site.anti_adblock_beacon_path)
                    .unwrap_or_else(|_| page_origin.clone()),
                key: None,
            });
        } else if segments.len() >= 2 && segments[0] == "p" && Uuid::parse_str(segments[1]).is_ok()
        {
            found.push(TrackerTag {
                kind: TrackerKind::Bootstrap,
                tag,
                script_origin: resolved.clone(),
                connect_origin: base
                    .join(&format!("/{}", segments.get(2).unwrap_or(&"")))
                    .unwrap_or_else(|_| page_origin.clone()),
                key: Some(segments[1].to_ascii_lowercase()),
            });
        } else if let Some(key) = tag.attr("data-write-key") {
            let endpoint = tag
                .attr("data-endpoint")
                .filter(|v| !v.is_empty())
                .unwrap_or("/api/collect");
            let endpoint = if endpoint.contains("{writeKey}") {
                endpoint.replacen("{writeKey}", key.trim(), 1)
            } else {
                format!("{}/{}", endpoint.trim_end_matches('/'), key.trim())
            };
            let connect_origin = base.join(&endpoint).unwrap_or_else(|_| page_origin.clone());
            found.push(TrackerTag {
                kind: TrackerKind::Direct,
                tag,
                script_origin: resolved,
                connect_origin,
                key: Some(key.trim().to_ascii_lowercase()),
            });
        }
    }
    found
}

fn key_hint(key: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{tail}")
}

/// One Content-Security-Policy: directive name to source list.
type Policy = Vec<(String, Vec<String>)>;

fn parse_policies(raw: &str) -> Vec<Policy> {
    raw.split(',')
        .map(|policy| {
            policy
                .split(';')
                .filter_map(|directive| {
                    let mut parts = directive.split_ascii_whitespace();
                    let name = parts.next()?.to_ascii_lowercase();
                    Some((name, parts.map(str::to_owned).collect()))
                })
                .collect::<Policy>()
        })
        .filter(|policy: &Policy| !policy.is_empty())
        .collect()
}

fn directive<'p>(policy: &'p Policy, names: &[&str]) -> Option<&'p [String]> {
    names.iter().find_map(|name| {
        policy
            .iter()
            .find(|(directive, _)| directive == name)
            .map(|(_, sources)| sources.as_slice())
    })
}

/// Whether one CSP source expression allows loading from `target` on a page at `page`.
fn source_allows(source: &str, target: &Url, page: &Url) -> bool {
    let source_lower = source.to_ascii_lowercase();
    let web = matches!(target.scheme(), "http" | "https");
    match source_lower.as_str() {
        "*" => return web,
        "'self'" => {
            return target.origin() == page.origin()
                || (page.scheme() == "http"
                    && target.scheme() == "https"
                    && target.host_str() == page.host_str())
        }
        _ if source_lower.starts_with('\'') => return false,
        _ => {}
    }
    if let Some(scheme) = source_lower.strip_suffix(':') {
        if !scheme.contains('/') {
            return target.scheme() == scheme || (scheme == "http" && target.scheme() == "https");
        }
    }
    let (scheme, rest) = match source_lower.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, source_lower.as_str()),
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(']') || authority.starts_with('[') => {
            (host, Some(port))
        }
        _ => (authority, None),
    };
    let scheme_ok = match scheme {
        Some(scheme) => {
            target.scheme() == scheme || (scheme == "http" && target.scheme() == "https")
        }
        None => {
            target.scheme() == page.scheme()
                || (page.scheme() == "http" && target.scheme() == "https")
        }
    };
    let Some(target_host) = target.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    let host_ok = match host.strip_prefix("*.") {
        Some(parent) => target_host.ends_with(&format!(".{parent}")),
        None => (host == "*" && web) || target_host == host,
    };
    let port_ok = match port {
        None => target.port().is_none(),
        Some("*") => true,
        Some(port) => target
            .port_or_known_default()
            .is_some_and(|actual| actual.to_string() == port),
    };
    let path_ok = source
        .split_once("://")
        .map_or(source, |(_, rest)| rest)
        .find('/')
        .is_none_or(|_| {
            let rest = source.split_once("://").map_or(source, |(_, rest)| rest);
            let path = &rest[authority.len()..];
            if path.ends_with('/') {
                target.path().starts_with(path)
            } else {
                target.path() == path
            }
        });
    scheme_ok && host_ok && port_ok && path_ok
}

fn csp_source_for(target: &Url, page: &Url) -> String {
    if target.origin() == page.origin() {
        "'self'".into()
    } else {
        target.origin().ascii_serialization()
    }
}

fn meta_policies(probe: &PageProbe<'_>) -> impl Iterator<Item = (usize, Policy)> {
    find_tags(probe.html, "meta")
        .into_iter()
        .filter_map(|meta| {
            let name = meta.attr("http-equiv")?;
            if !name.eq_ignore_ascii_case("content-security-policy") {
                return None;
            }
            Some((meta.offset, parse_policies(meta.attr("content")?)))
        })
        .flat_map(|(offset, policies)| policies.into_iter().map(move |policy| (offset, policy)))
}

fn csp_check(probe: &PageProbe<'_>, tracker: Option<&TrackerTag<'_>>) -> InstallCheck {
    let mut policies = parse_policies(probe.csp_header.unwrap_or_default());
    // Browsers enforce sandbox only in response headers, not meta policies.
    for policy in &policies {
        if let Some(flags) = directive(policy, &["sandbox"]) {
            if !flags
                .iter()
                .any(|v| v.eq_ignore_ascii_case("allow-scripts"))
            {
                return check("csp", CheckStatus::Fail, "The CSP sandbox disables script execution.", Some("Use tracking only on a trusted page where scripts are permitted; keep untrusted content sandboxed.".into()));
            }
            if !flags
                .iter()
                .any(|v| v.eq_ignore_ascii_case("allow-same-origin"))
            {
                return check("csp", CheckStatus::Warn, "The CSP sandbox gives the page an opaque origin.", Some("Verify collection from a trusted non-sandboxed page. Do not allowlist the null origin.".into()));
            }
        }
    }
    // Policies are in document order. Later meta elements cannot block the
    // script request retroactively, but still govern future event requests.
    let mut script_policy_count = policies.len();
    for (offset, policy) in meta_policies(probe) {
        policies.push(policy);
        if tracker.is_some_and(|script| offset < script.tag.offset) {
            script_policy_count = policies.len();
        }
    }

    let Some(tracker) = tracker else {
        return check(
            "csp",
            CheckStatus::Skip,
            "No tracker script to evaluate against the Content-Security-Policy.",
            None,
        );
    };
    if policies.is_empty() {
        return check(
            "csp",
            CheckStatus::Pass,
            "No Content-Security-Policy restricts the tracker.",
            None,
        );
    }
    let page = origin_url(probe.final_url);
    let nonce = tracker.tag.attr("nonce").map(|n| format!("'nonce-{n}'"));
    // A hash-based policy must cover every supported integrity entry.
    let integrity: std::collections::HashSet<_> = tracker
        .tag
        .attr("integrity")
        .unwrap_or_default()
        .split_ascii_whitespace()
        .filter_map(|token| {
            let hash = token.split('?').next()?;
            let (algorithm, digest) = hash.split_once('-')?;
            (matches!(algorithm, "sha256" | "sha384" | "sha512") && !digest.is_empty())
                .then(|| format!("'{hash}'"))
        })
        .collect();
    let mut relies_on_integrity = false;
    // Compute once per inline script, not once per untrusted policy expression.
    let hashes = (tracker.kind == TrackerKind::Inline).then(|| {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use sha2::{Digest, Sha256, Sha384, Sha512};
        let text = tracker.tag.text.replace("\r\n", "\n").replace('\r', "\n");
        [
            format!(
                "'sha256-{}'",
                STANDARD.encode(Sha256::digest(text.as_bytes()))
            ),
            format!(
                "'sha384-{}'",
                STANDARD.encode(Sha384::digest(text.as_bytes()))
            ),
            format!(
                "'sha512-{}'",
                STANDARD.encode(Sha512::digest(text.as_bytes()))
            ),
        ]
    });
    let mut script_blocks = std::collections::BTreeSet::new();
    let mut connect_blocked = false;
    let mut unknown_endpoint = false;
    let mut unverified_library = false;

    for (index, policy) in policies.iter().enumerate() {
        if index < script_policy_count {
            if let Some((name, sources)) = ["script-src-elem", "script-src", "default-src"]
                .into_iter()
                .find_map(|name| directive(policy, &[name]).map(|s| (name, s)))
            {
                let strict_dynamic = sources
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case("'strict-dynamic'"));
                let nonce_ok = nonce.as_ref().is_some_and(|n| sources.contains(n));
                let allowed = if let Some(hashes) = &hashes {
                    // Authorization of the init call does not extend to the script
                    // or bundle that defines Slimlytics.
                    unverified_library = true;
                    nonce_ok
                        || sources.iter().any(|s| hashes.contains(s))
                        || (!strict_dynamic
                            && sources
                                .iter()
                                .any(|s| s.eq_ignore_ascii_case("'unsafe-inline'"))
                            && !sources
                                .iter()
                                .any(|s| s.starts_with("'nonce-") || s.starts_with("'sha")))
                } else if nonce_ok
                    || (!strict_dynamic
                        && sources
                            .iter()
                            .any(|source| source_allows(source, &tracker.script_origin, &page)))
                {
                    true
                } else {
                    let matched = !integrity.is_empty()
                        && sources
                            .iter()
                            .filter(|source| integrity.contains(*source))
                            .collect::<std::collections::HashSet<_>>()
                            .len()
                            == integrity.len();
                    relies_on_integrity |= matched;
                    matched
                };
                if !allowed {
                    script_blocks.insert((name, strict_dynamic));
                }
            }
        }
        if let Some(sources) = directive(policy, &["connect-src", "default-src"]) {
            if tracker.kind == TrackerKind::Inline {
                unknown_endpoint = true;
                continue;
            }
            connect_blocked |= !sources
                .iter()
                .any(|source| source_allows(source, &tracker.connect_origin, &page));
        }
    }
    if script_blocks.is_empty() && unverified_library {
        return check(
            "csp",
            CheckStatus::Warn,
            "CSP permits the inline initialization, but the tracker library was not verified.",
            Some("Check the browser console for CSP errors loading the library before Slimlytics.init. Verify the collection request against connect-src or default-src in the Network panel.".into()),
        );
    }
    if script_blocks.is_empty() && unknown_endpoint {
        return check("csp", CheckStatus::Warn, "Cannot verify the inline tracker's collection endpoint without running JavaScript.", Some("Inspect the actual request in the browser Network panel and compare its URL with connect-src or default-src.".into()));
    }
    if script_blocks.is_empty() && !connect_blocked {
        if tracker.kind == TrackerKind::FirstParty
            && probe
                .script
                .iter()
                .chain(&probe.beacon)
                .any(|route| route.redirected)
        {
            return check("csp", CheckStatus::Warn, "A first-party route redirected. CSP authorization for the redirect chain is unverified.", Some("Check each redirect in the browser Network panel against script-src and connect-src, or serve the routes directly.".into()));
        }
        if relies_on_integrity {
            return check("csp", CheckStatus::Warn, "CSP matches the script's integrity metadata, but the script bytes were not verified.", Some("Confirm in the browser console that the script loads without an integrity error.".into()));
        }
        return check(
            "csp",
            CheckStatus::Pass,
            "The Content-Security-Policy allows the tracker script and its event requests.",
            None,
        );
    }
    let mut blocked = Vec::new();
    let mut remedies = Vec::new();
    for (name, strict_dynamic) in script_blocks {
        blocked.push(name);
        let target = if name == "default-src" {
            "a new script-src directive preserving the default sources"
        } else {
            name
        };
        remedies.push(if tracker.kind == TrackerKind::Inline {
            format!("authorize the inline initialization with a matching nonce in {target}")
        } else if strict_dynamic {
            format!("use a matching nonce on the tracker <script> and in {target} ({name} uses 'strict-dynamic', so host allowlists are ignored)")
        } else {
            format!(
                "allow {} in {target}",
                csp_source_for(&tracker.script_origin, &page)
            )
        });
    }
    if connect_blocked {
        blocked.push("connect-src");
        remedies.push(format!(
            "allow {} in connect-src",
            csp_source_for(&tracker.connect_origin, &page)
        ));
    }
    check(
        "csp",
        CheckStatus::Fail,
        format!(
            "The page's Content-Security-Policy blocks the tracker ({}).",
            blocked.join(", ")
        ),
        Some(format!(
            "Update the Content-Security-Policy to {}.",
            remedies.join(" and ")
        )),
    )
}

const SPA_MARKERS: &[(&str, &str)] = &[
    ("__next_data__", "Next.js"),
    ("id=\"__next\"", "Next.js"),
    ("id=\"__nuxt\"", "Nuxt"),
    ("data-sveltekit", "SvelteKit"),
    ("__sveltekit", "SvelteKit"),
    ("ng-version", "Angular"),
    ("data-reactroot", "React"),
    ("id=\"___gatsby\"", "Gatsby"),
    ("data-v-app", "Vue"),
];

/// Checks a fetched page and the first-party proxy probes for installation faults.
pub fn diagnose_page(probe: &PageProbe<'_>) -> Vec<InstallCheck> {
    let site = probe.site;
    let page_origin = probe.final_url.origin().ascii_serialization();
    let tags = find_tags(probe.html, "script");
    let trackers = tracker_tags(&tags, probe);
    let primary = trackers
        .iter()
        .find(|tracker| tracker.kind == TrackerKind::FirstParty)
        .or_else(|| trackers.first());
    let snippet = format!(
        r#"<script async src="{}"></script>"#,
        site.anti_adblock_js_path
    );
    let mut checks = vec![check(
        "page",
        CheckStatus::Pass,
        format!("Fetched {}.", probe.final_url),
        None,
    )];

    checks.push(match primary {
        None => check(
            "scriptTag",
            CheckStatus::Fail,
            format!("No Slimlytics script was found in the HTML of {}.", probe.final_url),
            Some(format!(
                "Add {snippet} to the <head> of the page's server-rendered HTML template (not injected later by other JavaScript) and deploy. If a tag manager or consent tool adds it, confirm it fires on this page."
            )),
        ),
        Some(tracker) => check(
            "scriptTag",
            CheckStatus::Pass,
            match tracker.kind {
                TrackerKind::FirstParty => "Found the first-party Slimlytics script.",
                TrackerKind::Bootstrap => "Found the Slimlytics bootstrap script.",
                TrackerKind::Direct => "Found the Slimlytics tracker script.",
                TrackerKind::Inline => "Found an inline Slimlytics.init call.",
            },
            None,
        ),
    });

    checks.push(match trackers.len() {
        0 => check("duplicateScripts", CheckStatus::Skip, "No tracker script to count.", None),
        1 => check("duplicateScripts", CheckStatus::Pass, "The tracker is installed once.", None),
        count => check(
            "duplicateScripts",
            CheckStatus::Warn,
            format!("{count} Slimlytics scripts are installed on this page."),
            Some(format!(
                "Keep only {snippet}. Extra copies re-initialize the tracker and can send page views under an old key or count them twice."
            )),
        ),
    });

    checks.push(match primary.map(|tracker| tracker.kind) {
        None => check("firstPartyProxy", CheckStatus::Skip, "No tracker script found.", None),
        Some(TrackerKind::FirstParty) => check(
            "firstPartyProxy",
            CheckStatus::Pass,
            format!("The script loads from your site at {}.", site.anti_adblock_js_path),
            None,
        ),
        Some(_) => check(
            "firstPartyProxy",
            CheckStatus::Warn,
            format!(
                "The tracker loads from {} rather than through your site, so content blockers often stop it.",
                primary.map_or(String::new(), |tracker| tracker.script_origin.origin().ascii_serialization())
            ),
            Some(format!(
                "Install the server configuration from Anti-adblock tracking and replace the tag with {snippet}."
            )),
        ),
    });

    let direct = primary.is_some_and(|tracker| tracker.kind != TrackerKind::FirstParty);
    let script_path = format!("{page_origin}{}", site.anti_adblock_js_path);
    checks.push(match &probe.script {
        _ if direct => check("scriptLoad", CheckStatus::Skip, "No first-party script tag detected. Verify direct loading in browser DevTools.", None),
        Some(ProbeResponse { truncated: true, .. }) => incomplete_check("scriptLoad"),
        None => check("scriptLoad", CheckStatus::Skip, "The first-party script route was not tested.", None),
        Some(ProbeResponse { error: Some(error), .. }) => check(
            "scriptLoad",
            CheckStatus::Fail,
            format!("Could not load {script_path}: {error}."),
            Some("Install the server configuration from Anti-adblock tracking and reload the web server.".into()),
        ),
        Some(ProbeResponse { status: Some(200), content_type, .. })
            if content_type.as_deref().is_some_and(|value| value.to_ascii_lowercase().contains("javascript")) =>
        {
            check("scriptLoad", CheckStatus::Pass, format!("{script_path} returns JavaScript."), None)
        }
        Some(ProbeResponse { status: Some(200), content_type, .. }) => check(
            "scriptLoad",
            CheckStatus::Fail,
            format!(
                "{script_path} returned {} instead of JavaScript: the proxy route is missing and the site's fallback page answered.",
                if content_type.as_deref().is_some_and(|value| value.to_ascii_lowercase().contains("html")) { "HTML".to_string() } else { content_type.clone().unwrap_or_else(|| "an unknown type".into()) }
            ),
            Some("Add the serverConfig from Anti-adblock tracking before the site's catch-all route and reload the web server.".into()),
        ),
        Some(ProbeResponse { status, .. }) => check(
            "scriptLoad",
            CheckStatus::Fail,
            format!("{script_path} returned HTTP {}.", status.map_or("error".into(), |s| s.to_string())),
            Some("Install the serverConfig from Anti-adblock tracking (with the current paths) and reload the web server.".into()),
        ),
    });

    let beacon_path = format!("{page_origin}{}", site.anti_adblock_beacon_path);
    checks.push(match &probe.beacon {
        _ if direct => check("beacon", CheckStatus::Skip, "No first-party bootstrap detected. Verify the configured collection request in browser DevTools.", None),
        Some(ProbeResponse { truncated: true, .. }) => incomplete_check("beacon"),
        None => check("beacon", CheckStatus::Skip, "The first-party collection route was not tested.", None),
        Some(ProbeResponse { error: Some(error), .. }) => check(
            "beacon",
            CheckStatus::Fail,
            format!("Could not reach {beacon_path}: {error}."),
            Some("Install the collection route from the serverConfig and reload the web server.".into()),
        ),
        Some(ProbeResponse { status: Some(200), content_type, .. }) if content_type.as_deref().is_some_and(|v| v.starts_with("application/json")) => check(
            "beacon",
            CheckStatus::Pass,
            format!("{beacon_path} reaches Slimlytics."),
            None,
        ),
        Some(ProbeResponse { status, .. }) => check(
            "beacon",
            CheckStatus::Fail,
            format!("{beacon_path} returned HTTP {}.", status.map_or("error".into(), |s| s.to_string())),
            Some(if *status == Some(403) {
                format!("Slimlytics refused the request's origin. Add {page_origin} to allowed origins in Settings.")
            } else {
                "Install the collection route from the serverConfig (it must forward to this site's current write key) and reload the web server.".into()
            }),
        ),
    });

    // A successful server GET does not establish browser loading or POST delivery across redirects.
    for (id, route) in [("scriptLoad", &probe.script), ("beacon", &probe.beacon)] {
        if route.as_ref().is_some_and(|r| r.redirected) {
            if let Some(result) = checks
                .iter_mut()
                .find(|c| c.id == id && c.status == CheckStatus::Pass)
            {
                *result = check(id, CheckStatus::Warn, "The proxy returned the expected response only after a redirect.", Some("Serve this route directly or verify the redirected request in the browser Network panel.".into()));
            }
        }
    }

    let current = site.write_key.to_string();
    let mismatched: Vec<&str> = trackers
        .iter()
        .filter_map(|tracker| tracker.key.as_deref())
        .filter(|key| *key != current)
        .collect();
    checks.push(match (primary, mismatched.first()) {
        (None, _) => check(
            "writeKey",
            CheckStatus::Skip,
            "No tracker script found.",
            None,
        ),
        (Some(_), Some(key)) => check(
            "writeKey",
            CheckStatus::Fail,
            format!(
                "The page sends events with write key {}, but this site's current key is {}.",
                key_hint(key),
                key_hint(&current)
            ),
            Some(format!(
                "The key was rotated or belongs to another site. Replace the tag with {snippet}."
            )),
        ),
        (Some(tracker), None)
            if tracker.kind == TrackerKind::Inline
                || (tracker.kind == TrackerKind::FirstParty
                    && checks
                        .iter()
                        .any(|c| matches!(c.id, "scriptLoad" | "beacon") && c.status != CheckStatus::Pass)) =>
        {
            check(
                "writeKey",
                CheckStatus::Skip,
                "Cannot verify the write key without an embedded key or verified bootstrap and collection route.",
                None,
            )
        }
        (Some(_), None) => check(
            "writeKey",
            CheckStatus::Pass,
            if trackers.iter().any(|tracker| tracker.key.is_some()) {
                "The page uses this site's current write key."
            } else {
                "The first-party proxy applies this site's write key."
            },
            None,
        ),
    });

    let host = probe.final_url.host_str().unwrap_or_default();
    checks.push(if site.allowed_origins.iter().any(|origin| origin == &page_origin) {
        check(
            "origin",
            CheckStatus::Pass,
            format!("{page_origin} is an allowed origin for this site."),
            None,
        )
    } else {
        check(
            "origin",
            CheckStatus::Fail,
            format!("Events from {page_origin} are rejected: it is not one of this site's allowed origins."),
            Some(format!(
                "Add {page_origin} to allowed origins in Settings{}.",
                if host.eq_ignore_ascii_case(&site.domain) { String::new() } else { format!(", or serve the page from {}", site.domain) }
            )),
        )
    });

    checks.push(csp_check(probe, primary));

    let lower = probe.html.to_ascii_lowercase();
    let framework = SPA_MARKERS
        .iter()
        .find(|(marker, _)| lower.contains(marker))
        .map(|(_, framework)| *framework);
    checks.push(match (framework, primary) {
        (_, None) | (None, _) => check("spa", CheckStatus::Skip, "No tracker or client-side router detected.", None),
        (Some(framework), Some(tracker)) if tracker.kind == TrackerKind::Inline => check(
            "spa",
            CheckStatus::Warn,
            format!("{framework} detected. Static inspection cannot verify inline navigation tracking."),
            Some("Navigate between routes and verify one page view per change. If autoTrack is false, call Slimlytics.page() after each navigation or enable automatic tracking.".into()),
        ),
        (Some(framework), Some(tracker))
            if tracker.tag.attr("data-auto-track").is_some_and(|value| value.eq_ignore_ascii_case("false")) =>
        {
            check(
                "spa",
                CheckStatus::Warn,
                format!("{framework} navigation detected, but automatic tracking is turned off, so route changes are not recorded."),
                Some("Remove data-auto-track=\"false\" from the tag, or call Slimlytics.page() after every client-side route change.".into()),
            )
        }
        (Some(framework), _) => check(
            "spa",
            CheckStatus::Pass,
            format!("{framework} navigation detected; the tracker records History API route changes automatically."),
            None,
        ),
    });

    let ingestion_remedy = Some(format!(
        "Open {} in a normal browser window (automated browsers are recorded as bot traffic) with content blockers off, then check again. If nothing arrives, fix the failed checks above.",
        probe.final_url
    ));
    checks.push(match probe.last_accepted_at {
        Some(last) if probe.now - last <= chrono::Duration::minutes(INGESTION_CONFIRMED_MINUTES) => check(
            "ingestion",
            CheckStatus::Pass,
            format!(
                "Ingestion confirmed: the last event arrived {} ago.",
                describe_minutes((probe.now - last).num_minutes().max(0))
            ),
            None,
        ),
        Some(last) => check(
            "ingestion",
            CheckStatus::Warn,
            format!(
                "No event in the last {INGESTION_CONFIRMED_MINUTES} minutes; the last arrived {} ago.",
                describe_minutes((probe.now - last).num_minutes().max(0))
            ),
            ingestion_remedy,
        ),
        None => check(
            "ingestion",
            CheckStatus::Fail,
            "No event has been received from this site yet.",
            ingestion_remedy,
        ),
    });
    checks
}

#[derive(Debug, Clone)]
pub struct FetchGuard {
    domain: String,
    #[cfg(test)]
    loopback_for_tests: bool,
}

impl FetchGuard {
    pub fn for_site(domain: &str) -> Self {
        Self {
            domain: domain.to_ascii_lowercase(),
            #[cfg(test)]
            loopback_for_tests: false,
        }
    }

    /// A guard that may contact `domain` on loopback, for local fixture servers.
    #[cfg(test)]
    pub(crate) fn loopback_for_tests(domain: &str) -> Self {
        Self {
            domain: domain.to_ascii_lowercase(),
            loopback_for_tests: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Fetched {
    pub redirected: bool,
    pub truncated: bool,
    pub final_url: Url,
    pub status: u16,
    pub content_type: Option<String>,
    pub csp: Option<String>,
    pub body: String,
}

/// Redirect hops followed before giving up.
const MAX_REDIRECTS: usize = 3;

impl FetchGuard {
    fn loopback(&self) -> bool {
        #[cfg(test)]
        {
            self.loopback_for_tests
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    /// The site's domain and its `www.` twin are the only hosts a check may contact.
    fn host_allowed(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let apex = self.domain.strip_prefix("www.").unwrap_or(&self.domain);
        host == self.domain || host == apex || host == format!("www.{apex}")
    }
}

// Only native global unicast IPv6. Transition mechanisms can embed private IPv4 destinations.
fn public_check_ip(ip: std::net::IpAddr) -> bool {
    if let std::net::IpAddr::V6(v6) = ip {
        let [first, second, ..] = v6.segments();
        if first & 0xe000 != 0x2000
            || first == 0x2002
            || (first == 0x2001 && second < 0x200)
            || (first == 0x3fff && second < 0x1000)
        {
            return false;
        }
    }
    crate::webhooks::is_public_ip(ip)
}

/// Refuses anything but plain HTTP(S) to the site's own public host on the default ports.
pub fn validate_destination(url: &Url, guard: &FetchGuard) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs are checked".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with credentials are not checked".into());
    }
    let host = match url.host() {
        Some(url::Host::Domain(domain)) => domain.to_ascii_lowercase(),
        Some(url::Host::Ipv4(ip)) => ip.to_string(),
        Some(url::Host::Ipv6(ip)) => ip.to_string(),
        None => return Err("the URL has no host".into()),
    };
    if !guard.host_allowed(&host) {
        return Err(format!(
            "{host} is not this site's domain ({})",
            guard.domain
        ));
    }
    if guard.loopback() {
        return Ok(());
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err(format!("{host} is not a public host"));
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if !public_check_ip(ip) {
            return Err(format!("{host} is not a public address"));
        }
    }
    if url.scheme() != "https" || url.port().is_some() {
        return Err("only HTTPS on port 443 is checked".into());
    }
    Ok(())
}

/// GETs `url`, following at most [`MAX_REDIRECTS`] redirects manually so every hop is
/// re-validated, connecting only to the public addresses its own DNS lookup returned (pinned,
/// so a second lookup cannot rebind to a private one), and reading at most `max_bytes`.
pub async fn guarded_get(
    url: Url,
    guard: &FetchGuard,
    max_bytes: usize,
) -> Result<Fetched, String> {
    guarded_get_with_policy(url, guard, max_bytes, false).await
}

pub(super) async fn guarded_get_with_policy(
    url: Url,
    guard: &FetchGuard,
    max_bytes: usize,
    strip_query: bool,
) -> Result<Fetched, String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        fetch_hops(url, guard, max_bytes, strip_query),
    )
    .await
    .map_err(|_| "check timed out".to_string())?
}

async fn fetch_hops(
    mut url: Url,
    guard: &FetchGuard,
    max_bytes: usize,
    strip_query: bool,
) -> Result<Fetched, String> {
    for hop in 0..=MAX_REDIRECTS {
        if strip_query {
            url.set_query(None);
            url.set_fragment(None);
        }
        validate_destination(&url, guard).map_err(|error| {
            if hop == 0 {
                error
            } else {
                "refused redirect to an unsafe destination".into()
            }
        })?;
        let host = url.host_str().unwrap_or_default().to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        let lookup = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let mut addresses: Vec<std::net::SocketAddr> = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio::net::lookup_host((lookup.as_str(), port)),
        )
        .await
        .map_err(|_| format!("DNS lookup for {host} timed out"))?
        .map_err(|error| format!("DNS lookup for {host} failed: {error}"))?
        .collect();
        addresses.sort_by_key(|address| !address.is_ipv4());
        #[cfg(test)]
        if guard.loopback() && host == "localhost" {
            // Exercise DNS fallback: the fixture listens only on 127.0.0.1.
            addresses.insert(
                0,
                std::net::SocketAddr::new(std::net::Ipv6Addr::LOCALHOST.into(), port),
            );
        }
        if addresses.is_empty() {
            return Err(format!("{host} did not resolve"));
        }
        if !guard.loopback()
            && addresses
                .iter()
                .any(|address| !public_check_ip(address.ip()))
        {
            return Err(format!("{host} resolves to a non-public address"));
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(10))
            .resolve_to_addrs(&lookup, &addresses)
            .build()
            .map_err(|error| error.to_string())?;
        let mut response = client
            .get(url.clone())
            .header(
                reqwest::header::USER_AGENT,
                "SlimlyticsInstallationCheck/1.0",
            )
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,*/*;q=0.5",
            )
            .send()
            .await
            .map_err(|error| format!("request to {host} failed: {}", without_url(&error)))?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| format!("{host} sent a redirect without a Location"))?;
            url = url
                .join(location)
                .map_err(|_| "refused redirect to an invalid URL".to_string())?;
            continue;
        }
        let header = |name: reqwest::header::HeaderName| {
            let values: Vec<&str> = response
                .headers()
                .get_all(name)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .collect();
            (!values.is_empty()).then(|| values.join(", "))
        };
        let content_type = header(reqwest::header::CONTENT_TYPE);
        let csp = header(reqwest::header::CONTENT_SECURITY_POLICY);
        let status = response.status().as_u16();
        let mut body = Vec::new();
        let mut truncated = status == 206;
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    let take = chunk.len().min(max_bytes - body.len());
                    body.extend_from_slice(&chunk[..take]);
                    if take < chunk.len() {
                        truncated = true;
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    return Err(format!("reading {host} failed: {}", without_url(&error)))
                }
            }
        }
        url.set_query(None);
        url.set_fragment(None);
        return Ok(Fetched {
            redirected: hop > 0,
            truncated,
            final_url: url,
            status,
            content_type,
            csp,
            body: String::from_utf8_lossy(&body).into_owned(),
        });
    }
    Err(format!("too many redirects (more than {MAX_REDIRECTS})"))
}

fn without_url(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    if let Some(url) = error.url() {
        message = message.replace(&format!(" for url ({url})"), "");
    }
    if error.is_timeout() {
        "timed out".into()
    } else if error.is_connect() {
        "could not connect".into()
    } else {
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn site() -> Site {
        Site {
            id: Uuid::new_v4(),
            name: "Shop".into(),
            domain: "shop.example.com".into(),
            timezone: "UTC".into(),
            allowed_origins: vec![
                "https://shop.example.com".into(),
                "https://www.shop.example.com".into(),
            ],
            retention_days: 365,
            write_key: Uuid::new_v4(),
            server_write_key: Uuid::new_v4(),
            proxy_key: Uuid::new_v4(),
            anti_adblock_server: "caddy".into(),
            anti_adblock_js_path: "/ef691dcaa3fd.js".into(),
            anti_adblock_beacon_path: "/9b3c2d1e4f5a".into(),
            icon_mode: "initials".into(),
            icon_background: None,
            icon_background_end: None,
            icon_foreground: None,
            icon_updated_at: None,
            internal_domains: Vec::new(),
            excluded_paths: Vec::new(),
            heatmap_paths: Vec::new(),
            created_at: Utc::now(),
        }
    }

    const ANALYTICS: &str = "https://slimlytics.com";
    const FOURTEEN_DAYS: i64 = 14 * 24 * 60;

    fn js_ok() -> Option<ProbeResponse> {
        Some(ProbeResponse {
            status: Some(200),
            content_type: Some("application/javascript; charset=utf-8".into()),
            error: None,
            redirected: false,
            truncated: false,
        })
    }
    fn beacon_ok() -> Option<ProbeResponse> {
        Some(ProbeResponse {
            status: Some(200),
            content_type: Some("application/json".into()),
            error: None,
            redirected: false,
            truncated: false,
        })
    }

    struct Page {
        site: Site,
        url: Url,
        html: String,
        csp: Option<String>,
        script: Option<ProbeResponse>,
        beacon: Option<ProbeResponse>,
        last: Option<DateTime<Utc>>,
    }

    impl Page {
        fn new(html: impl Into<String>) -> Self {
            Self {
                site: site(),
                url: Url::parse("https://shop.example.com/").unwrap(),
                html: html.into(),
                csp: None,
                script: js_ok(),
                beacon: beacon_ok(),
                last: Some(Utc::now() - Duration::minutes(2)),
            }
        }
        fn first_party(extra: &str) -> Self {
            Self::new(format!(
                "<!doctype html><html><head><script async src=\"/ef691dcaa3fd.js\"{extra}></script></head><body></body></html>"
            ))
        }
        fn run(&self) -> Vec<InstallCheck> {
            diagnose_page(&PageProbe {
                site: &self.site,

                final_url: &self.url,
                html: &self.html,
                csp_header: self.csp.as_deref(),
                script: self.script.clone(),
                beacon: self.beacon.clone(),
                last_accepted_at: self.last,
                now: Utc::now(),
            })
        }
    }

    fn check<'a>(checks: &'a [InstallCheck], id: &str) -> &'a InstallCheck {
        checks
            .iter()
            .find(|check| check.id == id)
            .unwrap_or_else(|| panic!("missing check {id}: {checks:?}"))
    }

    #[test]
    fn redirected_proxy_is_not_browser_verified() {
        for route in ["scriptLoad", "beacon"] {
            let mut page = Page::first_party("");
            page.csp = Some("script-src 'self'; connect-src 'self'".into());
            let probe = if route == "scriptLoad" {
                &mut page.script
            } else {
                &mut page.beacon
            };
            probe.as_mut().unwrap().redirected = true;
            let checks = page.run();
            assert_eq!(check(&checks, "csp").status, CheckStatus::Warn);
            assert_eq!(check(&checks, route).status, CheckStatus::Warn);
        }
    }

    #[test]
    fn base_uri_applies_only_at_base_insertion() {
        let base = "<base href='https://cdn.example.com/'>";
        let meta = r#"<meta http-equiv="Content-Security-Policy" content="base-uri 'self'">"#;
        let script = "<script src='/ef691dcaa3fd.js'></script>";
        let mut page = Page::new(format!("{base}{script}"));
        page.csp = Some("base-uri 'none'; script-src 'self'; connect-src 'self'".into());
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Pass);
        page.csp = Some("default-src 'self'; base-uri https://cdn.example.com".into());
        page.html = format!("{meta}{base}{script}");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Pass);
        page.html = format!("{base}{meta}{script}");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Fail);
    }

    #[test]
    fn numeric_attribute_references() {
        let mut page = Page::new(r#"<script src="&#47;ef691dcaa3fd.js"></script>"#);
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Pass);
        let key = page.site.write_key.to_string().replace('-', "&#x2D;");
        page.html = format!(r#"<script src="/tracker.js" data-write-key="{key}"></script>"#);
        assert_eq!(check(&page.run(), "writeKey").status, CheckStatus::Pass);
        assert_eq!(
            decode_entities("&amp;#47;&#38;lt;&#x2fZ&#0;"),
            "&#47;&lt;/Z�"
        );
    }

    // ---- cadence ----

    #[test]
    fn high_rate_silence_under_one_minute() {
        let now = Utc::now();
        let result = assess_cadence(
            now,
            Some(now - Duration::seconds(59)),
            100 * FOURTEEN_DAYS,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert_eq!(result.state, CadenceState::Outage);
        assert_eq!(result.expected_events, Some(98.3));
    }

    #[test]
    fn external_integrity_requires_all_supported_hashes_in_each_policy() {
        let a = "sha256-UKrncl34LNziTzcNi1++dMvQo82zXoldLUYSsQa4yts=";
        let b = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        let mut page = Page::first_party(&format!(" integrity='{a} {b}'"));
        for policy in [
            format!("script-src '{a}' '{b}'"),
            format!("script-src-elem 'strict-dynamic' '{b}' '{a}'"),
        ] {
            page.csp = Some(policy.clone());
            assert_eq!(check(&page.run(), "csp").status, CheckStatus::Warn);
            page.csp = Some(format!("{policy}, script-src '{a}'"));
            assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
            page.csp = Some(format!("{policy}; connect-src 'none'"));
            assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        }
    }

    #[test]
    fn inline_nonce_does_not_authorize_the_external_library() {
        let mut page = Page::new(
            "<script src='/tracker.js'></script><script nonce='ok'>Slimlytics.init({})</script>",
        );
        page.csp = Some("script-src 'nonce-ok'".into());
        let checks = page.run();
        let result = check(&checks, "csp");
        assert_eq!(result.status, CheckStatus::Warn);
        assert!(result.summary.contains("library"));
        page.csp = Some("script-src 'none'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
    }

    #[test]
    fn inline_hash_matches_exact_text() {
        let mut page = Page::new("<script>Slimlytics.init({})</script>");
        page.csp = Some("script-src 'sha256-UKrncl34LNziTzcNi1++dMvQo82zXoldLUYSsQa4yts='".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Warn);
        page.html = "<script> Slimlytics.init({})</script>".into();
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
    }

    #[test]
    fn busy_site_that_goes_silent_is_an_outage_with_remedies() {
        let now = Utc::now();
        // ~100 events an hour over two weeks, silent for an hour.
        let cadence = assess_cadence(
            now,
            Some(now - Duration::minutes(60)),
            100 * 24 * 14,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert_eq!(cadence.state, CadenceState::Outage);
        assert_eq!(cadence.typical_gap_minutes, Some(0));
        assert!(cadence.expected_events.unwrap() > 50.0);
        assert!(!cadence.remedies.is_empty());
        assert_eq!(cadence.last_event_at, Some(now - Duration::minutes(60)));
    }

    #[test]
    fn low_traffic_site_silent_for_hours_is_quiet_not_down() {
        let now = Utc::now();
        // ~2 events a day; silent for 12 hours is unremarkable.
        let cadence = assess_cadence(
            now,
            Some(now - Duration::hours(12)),
            28,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert!(
            matches!(cadence.state, CadenceState::Quiet | CadenceState::Healthy),
            "{cadence:?}"
        );
        assert_eq!(cadence.typical_gap_minutes, Some(720));
        assert!(cadence.summary.contains("normal"), "{}", cadence.summary);
    }

    #[test]
    fn recent_event_on_a_busy_site_is_healthy() {
        let now = Utc::now();
        let cadence = assess_cadence(
            now,
            Some(now - Duration::minutes(1)),
            100 * 24 * 14,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert_eq!(cadence.state, CadenceState::Healthy);
        assert!(cadence.remedies.is_empty());
    }

    #[test]
    fn moderately_overdue_site_is_delayed() {
        let now = Utc::now();
        // 1 event an hour, silent for 6 hours: unusual but not conclusive.
        let cadence = assess_cadence(
            now,
            Some(now - Duration::hours(6)),
            24 * 14,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert_eq!(cadence.state, CadenceState::Delayed, "{cadence:?}");
    }

    #[test]
    fn never_received_reports_no_data_with_install_remedy() {
        let cadence = assess_cadence(Utc::now(), None, 0, FOURTEEN_DAYS, None, None);
        assert_eq!(cadence.state, CadenceState::NoData);
        assert!(cadence.remedies.iter().any(|r| r.contains("snippet")));
    }

    #[test]
    fn rejections_after_the_last_event_escalate_and_explain_the_code() {
        let now = Utc::now();
        let cadence = assess_cadence(
            now,
            Some(now - Duration::hours(12)),
            28,
            FOURTEEN_DAYS,
            Some(now - Duration::minutes(5)),
            Some("origin"),
        );
        assert!(cadence.rejecting);
        assert_eq!(cadence.state, CadenceState::Delayed);
        assert!(
            cadence
                .remedies
                .iter()
                .any(|r| r.contains("allowed origins")),
            "{:?}",
            cadence.remedies
        );
    }

    #[test]
    fn events_only_before_the_window_count_as_delayed() {
        let now = Utc::now();
        let cadence = assess_cadence(
            now,
            Some(now - Duration::days(30)),
            0,
            FOURTEEN_DAYS,
            None,
            None,
        );
        assert_eq!(cadence.state, CadenceState::Delayed);
    }

    // ---- page diagnosis ----

    #[test]
    fn inline_endpoint_is_not_assumed_to_be_the_analytics_host() {
        let mut page =
            Page::new("<script nonce='ok'>Slimlytics.init({endpoint:'/local'})</script>");
        page.csp = Some("script-src 'nonce-ok'; connect-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Warn);
    }

    #[test]
    fn sandbox_headers_override_wildcards_but_meta_sandbox_is_ignored() {
        let mut page = Page::first_party("");
        page.html
            .push_str(r#"<meta http-equiv="Content-Security-Policy" content="sandbox">"#);
        page.csp = Some("script-src https://*; connect-src https://*".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
        page.csp = Some("sandbox allow-same-origin; default-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        page.csp = Some("sandbox allow-scripts allow-same-origin; default-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
    }

    #[test]
    fn meta_policy_only_restricts_subsequent_requests() {
        let script = r#"<script src="/ef691dcaa3fd.js"></script>"#;
        let meta = r#"<meta http-equiv="Content-Security-Policy" content="script-src 'none'; connect-src 'self'">"#;
        let mut page = Page::new(format!("<head>{script}{meta}</head>"));
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
        page.html = page.html.replace("'self'", "'none'");
        let checks = page.run();
        let result = check(&checks, "csp");
        assert_eq!(result.status, CheckStatus::Fail);
        assert!(result.summary.contains("connect-src"));
        assert!(!result.summary.contains("script-src"));
        page.html = format!("<head>{meta}{script}</head>");
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        page.html = format!("<head>{script}<base href='https://cdn.example.com/'></head>");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Pass);
    }

    #[test]
    fn base_and_meta_in_script_text_are_inert_but_real_base_changes_destination() {
        let mut page = Page::first_party("");
        page.html.push_str(r#"<script>const example = `<base href='https://cdn.example.com/'><meta http-equiv="Content-Security-Policy" content="default-src 'none'">`;</script>"#);
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
        page.html
            .insert_str(0, "<base href='https://cdn.example.com/'>");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Fail);
    }

    #[test]
    fn disabled_markup_is_not_an_installation() {
        let inert = "<template><template></template><script>let x='</template>';</script><script src='/ef691dcaa3fd.js'></script></template>";
        assert!(find_tags(inert, "script").is_empty());
        assert_eq!(
            find_tags(&format!("{inert}<script></script>"), "script").len(),
            1
        );
        let page = Page::new("<!-- <script src='/ef691dcaa3fd.js'></script> -->");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Fail);
    }

    #[test]
    fn csp_checks_inline_and_case_sensitive_paths() {
        let mut page = Page::new("<script>Slimlytics.init({})</script>");
        page.csp = Some("script-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        page.html = "<script nonce='ok'>Slimlytics.init({})</script>".into();
        page.csp = Some("script-src 'nonce-ok'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Warn);
        let mut page = Page::first_party("");
        for policy in [
            "script-src https://shop.example.com/assets/",
            "connect-src https://shop.example.com/9B3c2d1e4f5a",
        ] {
            page.csp = Some(policy.into());
            assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        }
        page.csp = Some("script-src https://shop.example.com/ef691dcaa3fd.js; connect-src https://shop.example.com/".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
    }

    #[test]
    fn ignore_script_literals_and_reject_html_beacon() {
        let mut page =
            Page::new("<script>const sample = `<script src='/ef691dcaa3fd.js'>`;</script>");
        page.beacon = Some(ProbeResponse {
            status: Some(200),
            content_type: Some("text/html".into()),
            error: None,
            redirected: false,
            truncated: false,
        });
        assert_eq!(check(&page.run(), "beacon").status, CheckStatus::Fail);
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Fail);
    }

    #[test]
    fn review_direct_delivery_skips_unused_proxy_routes() {
        let mut page = Page::new("");
        page.html = format!(
            r#"<script src="https://slimlytics.com/tracker.js" data-write-key="{}" data-endpoint="https://slimlytics.com/api/collect"></script>"#,
            page.site.write_key
        );
        page.script.as_mut().unwrap().status = Some(404);
        page.beacon.as_mut().unwrap().status = Some(404);
        let results = page.run();
        for id in ["scriptLoad", "beacon"] {
            assert_eq!(check(&results, id).status, CheckStatus::Skip);
        }
        assert_eq!(check(&results, "writeKey").status, CheckStatus::Pass);
    }

    #[test]
    fn review_nomodule_fallback_is_inert_in_modern_browsers() {
        let mut page = Page::first_party(" nomodule");
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Fail);
        page.html
            .push_str("<script type=module nomodule src='/ef691dcaa3fd.js'></script>");
        assert_eq!(
            check(&page.run(), "duplicateScripts").status,
            CheckStatus::Pass
        );
        assert_eq!(check(&page.run(), "scriptTag").status, CheckStatus::Pass);
    }

    #[test]
    fn correct_first_party_install_passes_every_check() {
        let page = Page::first_party("");
        let checks = page.run();
        for id in [
            "page",
            "scriptTag",
            "duplicateScripts",
            "firstPartyProxy",
            "scriptLoad",
            "beacon",
            "writeKey",
            "origin",
            "csp",
            "ingestion",
        ] {
            assert_eq!(
                check(&checks, id).status,
                CheckStatus::Pass,
                "{id}: {checks:?}"
            );
        }
        assert!(checks.iter().all(|c| c.status != CheckStatus::Fail));
    }

    #[test]
    fn missing_script_fails_with_snippet_remedy() {
        let page = Page::new("<html><head><script src=\"/app.js\"></script></head></html>");
        let checks = page.run();
        let tag = check(&checks, "scriptTag");
        assert_eq!(tag.status, CheckStatus::Fail);
        assert!(tag.remedy.as_deref().unwrap().contains("/ef691dcaa3fd.js"));
    }

    #[test]
    fn duplicate_scripts_warn() {
        let mut page = Page::new(String::new());
        page.html = format!(
            "<script async src='/ef691dcaa3fd.js'></script>\
             <SCRIPT src=\"https://slimlytics.com/tracker.js\" data-write-key=\"{}\"></SCRIPT>",
            page.site.write_key
        );
        let checks = page.run();
        let duplicate = check(&checks, "duplicateScripts");
        assert_eq!(duplicate.status, CheckStatus::Warn);
        assert!(duplicate.summary.contains('2'));
    }

    #[test]
    fn stale_or_foreign_write_key_fails_without_exposing_it_fully() {
        let other = Uuid::new_v4();
        let page = Page::new(format!(
            "<script src=\"https://slimlytics.com/tracker.js\" data-write-key=\"{other}\" data-endpoint=\"https://slimlytics.com/api/collect\"></script>"
        ));
        let checks = page.run();
        let key = check(&checks, "writeKey");
        assert_eq!(key.status, CheckStatus::Fail);
        let json = serde_json::to_string(&checks).unwrap();
        assert!(!json.contains(&other.to_string()), "{json}");
        assert!(!json.contains(&page.site.write_key.to_string()), "{json}");
        let other = other.to_string();
        assert!(key.summary.contains(&other[other.len() - 4..]));
        // Loaded straight from the analytics host: works, but blockable.
        assert_eq!(check(&checks, "firstPartyProxy").status, CheckStatus::Warn);
    }

    #[test]
    fn bootstrap_path_with_another_key_is_a_mismatch() {
        let other = Uuid::new_v4();
        let page = Page::new(format!(
            "<script src=\"https://slimlytics.com/p/{other}/9b3c2d1e4f5a\"></script>"
        ));
        assert_eq!(check(&page.run(), "writeKey").status, CheckStatus::Fail);
    }

    #[test]
    fn page_served_from_an_unlisted_origin_fails_origin_check() {
        let mut page = Page::first_party("");
        page.url = Url::parse("https://staging.shop.example.com/").unwrap();
        let origin = check(&page.run(), "origin").clone();
        assert_eq!(origin.status, CheckStatus::Fail);
        assert!(origin
            .remedy
            .unwrap()
            .contains("https://staging.shop.example.com"));
    }

    #[test]
    fn csp_blocking_the_script_or_beacon_fails_with_directive_remedy() {
        let mut page = Page::first_party("");
        page.csp = Some("default-src 'none'; script-src https://cdn.example.net".into());
        let csp = check(&page.run(), "csp").clone();
        assert_eq!(csp.status, CheckStatus::Fail);
        let remedy = csp.remedy.unwrap();
        assert!(remedy.contains("script-src"), "{remedy}");
        assert!(remedy.contains("connect-src"), "{remedy}");

        page.csp = Some("default-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
    }

    #[test]
    fn csp_in_meta_tag_and_direct_install_needs_analytics_origin() {
        let page = Page::new(format!(
            "<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'self'; connect-src 'self'\">\
             <script src=\"https://slimlytics.com/tracker.js\" data-write-key=\"{}\"></script>",
            Uuid::nil()
        ));
        let mut page = page;
        page.html = page
            .html
            .replace(&Uuid::nil().to_string(), &page.site.write_key.to_string());
        let csp = check(&page.run(), "csp").clone();
        assert_eq!(csp.status, CheckStatus::Fail);
        assert!(csp.remedy.unwrap().contains(ANALYTICS));
    }

    #[test]
    fn review_effective_script_remedy() {
        let mut page = Page::first_party("");
        for sources in ["'none'", "'nonce-test' 'strict-dynamic'"] {
            page.csp = Some(format!("script-src 'self'; script-src-elem {sources}"));
            let checks = page.run();
            let csp = check(&checks, "csp");
            assert!(csp.remedy.as_ref().unwrap().contains("script-src-elem"));
            assert!(csp.summary.contains("script-src-elem"));
        }
    }

    #[test]
    fn review_unverified_beacon_never_passes_key() {
        let mut page = Page::first_party("");
        page.beacon = Some(ProbeResponse {
            error: Some("wrong key".into()),
            ..Default::default()
        });
        assert_ne!(check(&page.run(), "writeKey").status, CheckStatus::Pass);
    }

    #[test]
    fn strict_dynamic_requires_a_nonce_on_the_tag() {
        let mut page = Page::first_party("");
        page.csp = Some("script-src 'nonce-r4nd0m' 'strict-dynamic'; connect-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Fail);
        let mut page = Page::first_party(" nonce=\"r4nd0m\"");
        page.csp = Some("script-src 'nonce-r4nd0m' 'strict-dynamic'; connect-src 'self'".into());
        assert_eq!(check(&page.run(), "csp").status, CheckStatus::Pass);
    }

    #[test]
    fn inline_spa_options_are_not_assumed_to_enable_navigation() {
        let page = Page::new(
            "<div id='__NEXT_DATA__'></div><script>Slimlytics.init({autoTrack:false})</script>",
        );
        let checks = page.run();
        let spa = check(&checks, "spa");
        assert_eq!(spa.status, CheckStatus::Warn);
        assert!(spa.remedy.as_deref().unwrap().contains("autoTrack"));
    }

    #[test]
    fn spa_with_auto_tracking_disabled_warns() {
        let mut page = Page::first_party(" data-auto-track=\"false\"");
        page.html
            .push_str("<div id=\"__next\"></div><script id=\"__NEXT_DATA__\"></script>");
        assert_eq!(check(&page.run(), "spa").status, CheckStatus::Warn);
        let mut page = Page::first_party("");
        page.html.push_str("<div id=\"__next\"></div>");
        assert_eq!(check(&page.run(), "spa").status, CheckStatus::Pass);
        assert_eq!(
            check(&Page::first_party("").run(), "spa").status,
            CheckStatus::Skip
        );
    }

    #[test]
    fn proxy_route_serving_html_or_404_fails() {
        let mut page = Page::first_party("");
        page.script = Some(ProbeResponse {
            status: Some(200),
            content_type: Some("text/html".into()),
            error: None,
            redirected: false,
            truncated: false,
        });
        let load = check(&page.run(), "scriptLoad").clone();
        assert_eq!(load.status, CheckStatus::Fail);
        assert!(load.summary.contains("HTML"), "{}", load.summary);

        page.script = js_ok();
        page.beacon = Some(ProbeResponse {
            status: Some(404),
            content_type: None,
            error: None,
            redirected: false,
            truncated: false,
        });
        assert_eq!(check(&page.run(), "beacon").status, CheckStatus::Fail);
    }

    #[test]
    fn ingestion_is_confirmed_only_by_a_recent_event() {
        let mut page = Page::first_party("");
        page.last = Some(Utc::now() - Duration::hours(3));
        assert_eq!(check(&page.run(), "ingestion").status, CheckStatus::Warn);
        page.last = None;
        assert_eq!(check(&page.run(), "ingestion").status, CheckStatus::Fail);
    }

    // ---- destination guard ----

    #[test]
    fn guard_refuses_private_foreign_and_credentialed_destinations() {
        let guard = FetchGuard::for_site("shop.example.com");
        for bad in [
            "https://127.0.0.1/",
            "https://10.0.0.5/",
            "https://169.254.169.254/latest/meta-data/",
            "https://[::1]/",
            "https://localhost/",
            "https://evil.example.net/",
            "https://shop.example.com.evil.net/",
            "https://user:pw@shop.example.com/",
            "https://shop.example.com:8443/",
            "http://shop.example.com/",
            "ftp://shop.example.com/",
            "file:///etc/passwd",
        ] {
            let url = Url::parse(bad).unwrap();
            assert!(validate_destination(&url, &guard).is_err(), "{bad}");
        }
        for good in [
            "https://shop.example.com/pricing",
            "https://www.shop.example.com/",
        ] {
            assert!(
                validate_destination(&Url::parse(good).unwrap(), &guard).is_ok(),
                "{good}"
            );
        }
    }

    #[test]
    fn guard_refuses_a_site_whose_domain_is_a_private_address() {
        let guard = FetchGuard::for_site("10.0.0.5");
        assert!(validate_destination(&Url::parse("https://10.0.0.5/").unwrap(), &guard).is_err());
    }

    /// A one-shot local HTTP server answering each connection with the next canned response.
    async fn serve(responses: Vec<String>) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0u8; 4096];
                let _ = socket.read(&mut buffer).await;
                let response = response.replace("{port}", &port.to_string());
                socket.write_all(response.as_bytes()).await.unwrap();
                let _ = socket.shutdown().await;
            }
        });
        port
    }

    fn loopback_guard() -> FetchGuard {
        FetchGuard {
            domain: "localhost".into(),
            loopback_for_tests: true,
        }
    }

    #[tokio::test]
    async fn guarded_get_follows_same_site_redirects_and_reads_csp() {
        let port = serve(vec![
            "HTTP/1.1 301 Moved\r\nLocation: http://localhost:{port}/home\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Security-Policy: default-src 'self'\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>".into(),
        ])
        .await;
        let fetched = guarded_get(
            Url::parse(&format!("http://localhost:{port}/")).unwrap(),
            &loopback_guard(),
            13,
        )
        .await
        .unwrap();
        assert!(!fetched.truncated);
        assert!(fetched.redirected);
        assert_eq!(fetched.status, 200);
        assert_eq!(fetched.final_url.path(), "/home");
        assert_eq!(fetched.csp.as_deref(), Some("default-src 'self'"));
        assert_eq!(fetched.body, "<html></html>");
    }

    #[tokio::test]
    async fn guarded_get_refuses_redirects_to_other_hosts_or_private_addresses() {
        for location in [
            "http://169.254.169.254/latest/meta-data/",
            "http://evil.example.net/",
            "http://127.0.0.1:{port}/",
        ] {
            let port = serve(vec![format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )])
            .await;
            let error = guarded_get(
                Url::parse(&format!("http://localhost:{port}/")).unwrap(),
                &loopback_guard(),
                1024,
            )
            .await
            .unwrap_err();
            assert!(error.contains("redirect"), "{location}: {error}");
        }
    }

    #[tokio::test]
    async fn guarded_get_stops_redirect_loops_and_caps_the_body() {
        let hop = "HTTP/1.1 302 Found\r\nLocation: http://localhost:{port}/again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string();
        let port = serve(vec![
            hop.clone(),
            hop.clone(),
            hop.clone(),
            hop.clone(),
            hop,
        ])
        .await;
        let error = guarded_get(
            Url::parse(&format!("http://localhost:{port}/")).unwrap(),
            &loopback_guard(),
            1024,
        )
        .await
        .unwrap_err();
        assert!(error.contains("too many redirects"), "{error}");

        let body = "x".repeat(5000);
        let port = serve(vec![format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n{body}"
        )])
        .await;
        let fetched = guarded_get(
            Url::parse(&format!("http://localhost:{port}/")).unwrap(),
            &loopback_guard(),
            1024,
        )
        .await
        .unwrap();
        assert_eq!(fetched.body.len(), 1024);
        assert!(fetched.truncated);
        let mut page = Page::first_party("");
        page.script = Some(ProbeResponse {
            truncated: true,
            ..Default::default()
        });
        let results = page.run();
        assert_eq!(check(&results, "scriptLoad").status, CheckStatus::Warn);
        assert_eq!(check(&results, "writeKey").status, CheckStatus::Skip);
    }
}
