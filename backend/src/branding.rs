//! White-label client reporting (#161): pure rules for portfolio branding. Uploaded logos are
//! parsed and rebuilt without metadata, client-safe templates bound what a branded report may
//! contain, and client emails are composed here. Database access and routes live in
//! `app/branding.rs`; see docs/WHITE_LABEL.md.
use crate::briefings::{
    ai_visitors_label, change_label, clean, period_days, period_label, thousands, Briefing,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};

pub const MAX_DISPLAY_NAME: usize = 60;
pub const MAX_FOOTER: usize = 160;
pub const MAX_LOGO_BYTES: usize = 128 * 1024;
const LOGO_SIDE: std::ops::RangeInclusive<u32> = 16..=2048;
/// The logo's Content-ID in branded emails.
pub const LOGO_CID: &str = "brand-logo";

/// What a client may see. Shared dashboards and PDFs are limited to `metrics`; emails always
/// omit tracking issues, SEO tasks, recommended actions and dashboard links.
#[derive(Debug, PartialEq, Eq)]
pub struct Template {
    pub key: &'static str,
    pub metrics: &'static [&'static str],
    pub email_records: bool,
    pub email_ai_referrals: bool,
}

/// Mirrored by `BRAND_TEMPLATES` in frontend/src/lib/branding.ts.
pub const TEMPLATES: &[Template] = &[
    Template {
        key: "overview",
        metrics: &["visitors", "pageViews", "sessions", "trend"],
        email_records: false,
        email_ai_referrals: false,
    },
    Template {
        key: "acquisition",
        metrics: &[
            "visitors",
            "pageViews",
            "sessions",
            "trend",
            "referrers",
            "countries",
            "campaigns",
        ],
        email_records: false,
        email_ai_referrals: true,
    },
    Template {
        key: "full",
        metrics: &[
            "visitors",
            "pageViews",
            "sessions",
            "bounceRate",
            "avgDuration",
            "trend",
            "pages",
            "referrers",
            "countries",
            "devices",
            "campaigns",
        ],
        email_records: true,
        email_ai_referrals: true,
    },
];

pub const DEFAULT_TEMPLATE: &str = "overview";

pub fn template(key: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.key == key)
}

/// Refuses, rather than drops, metrics outside the template so nobody publishes by mistake.
pub fn metrics_allowed(template: &Template, metrics: &[String]) -> Result<(), String> {
    match metrics
        .iter()
        .find(|metric| !template.metrics.contains(&metric.as_str()))
    {
        Some(metric) => Err(format!(
            "{metric} is not part of the portfolio's {} template",
            template.key
        )),
        None => Ok(()),
    }
}

/// Trimmed single-line text without control or text-direction characters.
pub fn clean_brand_text(value: &str, max: usize, field: &str) -> Result<String, String> {
    let value = value.trim();
    let hidden =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if value.chars().count() > max || value.chars().any(hidden) {
        return Err(format!(
            "{field} must be a single line of at most {max} characters"
        ));
    }
    Ok(value.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Logo {
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn data_url(content_type: &str, body: &[u8]) -> String {
    format!("data:{content_type};base64,{}", STANDARD.encode(body))
}

/// Validates an uploaded logo by its bytes (never its name or declared type) and rebuilds it
/// from the parts needed to draw it. SVG and other active or animated formats are refused, and
/// metadata (EXIF location, comments) and anything after the image are dropped.
pub fn sanitize_logo(bytes: &[u8]) -> Result<Logo, String> {
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(format!("logo must be at most {} KB", MAX_LOGO_BYTES / 1024));
    }
    let (content_type, parsed) = if bytes.starts_with(PNG_SIGNATURE) {
        ("image/png", rebuild_png(bytes))
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        ("image/jpeg", rebuild_jpeg(bytes))
    } else {
        return Err("logo must be a PNG or JPEG".into());
    };
    let (body, width, height) = parsed.ok_or("logo is damaged or uses an unsupported format")?;
    if !LOGO_SIDE.contains(&width) || !LOGO_SIDE.contains(&height) {
        return Err(format!(
            "logo must be {}-{} pixels on each side",
            LOGO_SIDE.start(),
            LOGO_SIDE.end()
        ));
    }
    // Decode only after stripping metadata and bounding dimensions. Structural checks
    // alone cannot detect corrupt compressed pixels or missing JPEG tables.
    image::load_from_memory(&body).map_err(|_| "logo pixels could not be decoded")?;
    Ok(Logo {
        content_type,
        body,
        width,
        height,
    })
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn rebuild_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut out = PNG_SIGNATURE.to_vec();
    let mut at = PNG_SIGNATURE.len();
    let mut size = None;
    let (mut palette, mut needs_palette, mut pixels) = (false, false, false);
    loop {
        let length = be32(bytes, at)? as usize;
        let end = at.checked_add(length)?.checked_add(12)?;
        let whole = bytes.get(at..end)?;
        let (kind, data) = (&whole[4..8], &whole[8..8 + length]);
        if crc32(&whole[4..8 + length]) != be32(whole, 8 + length)? {
            return None;
        }
        // The header comes first and only once.
        if (kind == b"IHDR") != size.is_none() {
            return None;
        }
        let keep = match kind {
            b"IHDR" => {
                if length != 13 {
                    return None;
                }
                let (depth, color) = (data[8], data[9]);
                let valid = match color {
                    0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(depth, 8 | 16),
                    _ => false,
                };
                if !valid || data[10] != 0 || data[11] != 0 || data[12] > 1 {
                    return None;
                }
                needs_palette = color == 3;
                size = Some((be32(data, 0)?, be32(data, 4)?));
                true
            }
            b"PLTE" => {
                palette = true;
                true
            }
            b"IDAT" => {
                pixels |= length > 0;
                true
            }
            b"IEND" => {
                if !pixels || (needs_palette && !palette) {
                    return None;
                }
                out.extend(whole);
                let (width, height) = size?;
                return Some((out, width, height));
            }
            b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"sBIT" => true,
            // An unknown critical chunk (uppercase first letter) changes how pixels decode.
            _ if kind[0].is_ascii_uppercase() => return None,
            _ => false,
        };
        if keep {
            out.extend(whole);
        }
        at = end;
    }
}

fn rebuild_jpeg(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut out = vec![0xFF, 0xD8];
    let mut at = 2;
    let mut size = None;
    let mut scanned = false;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let mut marker = *bytes.get(at + 1)?;
        while marker == 0xFF {
            at += 1;
            marker = *bytes.get(at + 1)?;
        }
        if marker == 0xD9 {
            out.extend([0xFF, 0xD9]);
            let (width, height) = size.filter(|_| scanned)?;
            return Some((out, width, height));
        }
        let length = usize::from(u16::from_be_bytes([
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]));
        if length < 2 {
            return None;
        }
        let end = at + 2 + length;
        let whole = bytes.get(at..end)?;
        let data = &whole[4..];
        let keep = match marker {
            // Baseline, extended and progressive frames; grayscale or three-channel color.
            0xC0..=0xC2 => {
                let components = usize::from(*data.get(5)?);
                if size.is_some()
                    || !matches!(components, 1 | 3)
                    || data.len() != 6 + 3 * components
                {
                    return None;
                }
                let side = |i: usize| u32::from(u16::from_be_bytes([data[i], data[i + 1]]));
                size = Some((side(3), side(1)));
                true
            }
            // Huffman and quantization tables, restart interval.
            0xC4 | 0xDB | 0xDD => true,
            0xDA => {
                size?;
                true
            }
            // Adobe's color-transform flag is needed to decode; other application data is not.
            0xEE => data.len() == 12 && data.starts_with(b"Adobe"),
            0xE0..=0xEF | 0xFE => false,
            _ => return None,
        };
        if keep {
            out.extend(whole);
        }
        at = end;
        if marker == 0xDA {
            let start = at;
            // Entropy-coded data runs to the next marker that is not a stuffed 0xFF or restart.
            loop {
                if *bytes.get(at)? == 0xFF && !matches!(bytes.get(at + 1)?, 0x00 | 0xD0..=0xD7) {
                    break;
                }
                at += 1;
            }
            scanned |= at > start;
            out.extend(&bytes[start..at]);
        }
    }
}

/// Branding for one client email.
#[derive(Debug, Clone)]
pub struct EmailBrand {
    pub name: String,
    pub accent: Option<String>,
    pub footer: String,
    pub attribution: bool,
    pub template: &'static Template,
    /// Whether the message carries an inline logo.
    pub logo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientEmail {
    pub subject: String,
    pub text: String,
    pub html: String,
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

const ATTRIBUTION: &str = "Privacy-first stats by Slimlytics";

/// A client-safe report: totals and per-site traffic, plus what the template adds. Internal
/// findings (tracking issues, SEO tasks, recommended actions) are never read here.
pub fn compose_client(b: &Briefing, brand: &EmailBrand, unsubscribe_url: &str) -> ClientEmail {
    let sum = |value: fn(&crate::briefings::SiteDigest) -> i64| b.sites.iter().map(value).sum();
    let (views, previous_views): (i64, i64) =
        (sum(|s| s.page_views), sum(|s| s.previous_page_views));
    let (visitors, previous_visitors): (i64, i64) =
        (sum(|s| s.visitors), sum(|s| s.previous_visitors));
    let comparable = b.sites.iter().all(|s| s.comparison_available);
    let change = |available: bool, now: i64, before: i64| {
        if available {
            change_label(now, before)
        } else {
            "comparison unavailable".into()
        }
    };
    let name = clean(&brand.name, MAX_DISPLAY_NAME);
    let title = format!("{name} {}", b.cadence.noun());
    let period = format!("{} (times in {})", period_label(b), b.timezone);
    let views_change = change(comparable, views, previous_views);
    let visitors_change = change(comparable, visitors, previous_visitors);
    let count = b.sites.len();
    let subject = format!(
        "{title}: {} page views ({views_change}) across {count} site{}",
        thousands(views),
        if count == 1 { "" } else { "s" }
    );
    let days = period_days(b);
    let versus = if days == 1 {
        "previous day".to_owned()
    } else {
        format!("previous {days} days")
    };
    let sites: Vec<(String, String, String, String)> = b
        .sites
        .iter()
        .map(|s| {
            (
                clean(&s.name, 80),
                thousands(s.page_views),
                change(s.comparison_available, s.page_views, s.previous_page_views),
                thousands(s.visitors),
            )
        })
        .collect();
    let mut notes: Vec<String> = vec![];
    if b.omitted_sites > 0 {
        notes.push(format!(
            "{} more site{} not shown.",
            b.omitted_sites,
            if b.omitted_sites == 1 { "" } else { "s" }
        ));
    }
    if brand.template.email_records {
        notes.extend(b.sites.iter().filter_map(|s| {
            let r = s.record.as_ref()?;
            Some(format!(
                "{}: best day in a year, {} with {} page views (previous best {}).",
                clean(&s.name, 80),
                r.date.format("%a %-d %b"),
                thousands(r.page_views),
                thousands(r.previous_best)
            ))
        }));
    }
    if brand.template.email_ai_referrals {
        notes.push(ai_visitors_label(b));
    }
    let mut footer: Vec<String> = vec![];
    if !brand.footer.is_empty() {
        footer.push(clean(&brand.footer, MAX_FOOTER));
    }
    if brand.attribution {
        footer.push(ATTRIBUTION.into());
    }
    let unsubscribe = format!("Unsubscribe from this {}", b.cadence.noun());

    let mut text = format!(
        "{title}\n{period}\n\nSUMMARY\n  Page views: {} ({views_change} vs {versus})\n  Visitors: {} ({visitors_change})\n\nSITES\n",
        thousands(views),
        thousands(visitors)
    );
    for (site, views, change, visitors) in &sites {
        text.push_str(&format!(
            "  {site}: {views} views ({change}), {visitors} visitors\n"
        ));
    }
    if !notes.is_empty() {
        text.push_str("\nHIGHLIGHTS\n");
        for note in &notes {
            text.push_str(&format!("  {note}\n"));
        }
    }
    text.push('\n');
    for line in &footer {
        text.push_str(&format!("{line}\n"));
    }
    text.push_str(&format!("{unsubscribe}: {unsubscribe_url}\n"));

    let accent = escape(brand.accent.as_deref().unwrap_or("#334155"));
    let logo = if brand.logo {
        format!(
            "<img src=\"cid:{LOGO_CID}\" alt=\"{}\" style=\"display:block;max-width:200px;max-height:64px;margin:0 0 12px\">",
            escape(&name)
        )
    } else {
        String::new()
    };
    let cell = "style=\"padding:8px;border-bottom:1px solid #dddddd;text-align:left\"";
    let rows: String = sites
        .iter()
        .map(|(site, views, change, visitors)| {
            format!(
                "<tr><td {cell}>{}</td><td {cell}>{views}</td><td {cell}>{}</td><td {cell}>{visitors}</td></tr>",
                escape(site),
                escape(change)
            )
        })
        .collect();
    let notes: String = notes
        .iter()
        .map(|note| format!("<li>{}</li>", escape(note)))
        .collect();
    let footer: String = footer
        .iter()
        .map(|line| format!("<p style=\"margin:0 0 4px\">{}</p>", escape(line)))
        .collect();
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
<body style=\"margin:0;padding:24px;font:15px/1.5 Arial,sans-serif;color:#111111;background:#ffffff\">\
<div style=\"max-width:640px;margin:0 auto;border-top:4px solid {accent};padding-top:20px\">{logo}\
<h1 style=\"font-size:22px;margin:0\">{title}</h1><p style=\"margin:4px 0 20px;color:#444444\">{period}</p>\
<p><strong style=\"font-size:24px\">{}</strong> page views ({views_change} vs {versus})<br>\
<strong style=\"font-size:24px\">{}</strong> visitors ({visitors_change})</p>\
<table style=\"width:100%;border-collapse:collapse\"><thead><tr><th {cell}>Site</th><th {cell}>Page views</th>\
<th {cell}>Change</th><th {cell}>Visitors</th></tr></thead><tbody>{rows}</tbody></table>{}\
<div style=\"margin-top:24px;font-size:12px;color:#444444\">{footer}\
<p style=\"margin:0\"><a href=\"{}\" style=\"color:#444444\">{unsubscribe}</a></p></div></div></body></html>",
        thousands(views),
        thousands(visitors),
        if notes.is_empty() {
            String::new()
        } else {
            format!("<ul>{notes}</ul>")
        },
        escape(unsubscribe_url),
        title = escape(&title),
        period = escape(&period),
    );
    ClientEmail {
        subject,
        text,
        html,
    }
}
