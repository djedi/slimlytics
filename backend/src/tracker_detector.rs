//! Free public tracker detector: which analytics, tag-manager, product, replay and advertising
//! vendors a page loads, plus installation findings, limits and a setup call to action.
//!
//! The browser runs the same signatures locally (`frontend/src/lib/tracker-detector.ts`) on
//! pasted HTML, so a server fetch is only the fallback. The server path reuses the installation
//! check's [`FetchGuard`]: public HTTPS hosts only, at most 3 same-site redirects, capped bodies.
//! The page body is scanned in memory and dropped; only vendor ids, which signature matched and
//! counts are returned, never page excerpts.

use super::{health::guarded_get_with_policy, FetchGuard};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use url::Url;

/// Largest page the public detector reads.
pub const DETECTOR_MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    pub id: String,
    pub name: String,
    pub category: String,
    pub cookieless: bool,
    pub patterns: Vec<String>,
    pub loaders: Vec<String>,
}

/// Vendor signatures shared with the browser detector (a test keeps the copies identical).
pub fn signatures() -> &'static [Signature] {
    static SIGNATURES: OnceLock<Vec<Signature>> = OnceLock::new();
    SIGNATURES.get_or_init(|| {
        serde_json::from_str(include_str!("tracker_signatures.json"))
            .expect("tracker_signatures.json is valid")
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedVendor {
    pub id: String,
    pub name: String,
    pub category: String,
    pub cookieless: bool,
    /// The signature that matched (from our list, never page text).
    pub evidence: String,
    /// How many loader snippets were found; more than one usually means a duplicate install.
    pub loader_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: &'static str,
    /// `pass`, `info`, `warn` or `fail`.
    pub severity: &'static str,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cta {
    pub headline: String,
    pub label: String,
    pub href: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DetectorReport {
    /// `browser` (pasted HTML) or `server` (fetched by URL).
    pub source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_url: Option<String>,
    pub vendors: Vec<DetectedVendor>,
    pub findings: Vec<Finding>,
    pub limits: Vec<String>,
    pub cta: Cta,
}

pub fn detect_vendors(html: &str) -> Vec<DetectedVendor> {
    let text = super::health::tracker_script_text(html);
    signatures()
        .iter()
        .filter_map(|signature| {
            let evidence = signature
                .patterns
                .iter()
                .find(|pattern| text.contains(pattern.as_str()))?;
            let counts = signature
                .loaders
                .iter()
                .map(|loader| text.matches(loader.as_str()).count());
            // Slimlytics auto-configuration and explicit init can describe one install.
            let loader_count = if signature.id == "slimlytics" {
                counts.max().unwrap_or(0)
            } else {
                counts.sum()
            };
            Some(DetectedVendor {
                id: signature.id.clone(),
                name: signature.name.clone(),
                category: signature.category.clone(),
                cookieless: signature.cookieless,
                evidence: evidence.clone(),
                loader_count,
            })
        })
        .collect()
}

fn finding(
    id: &'static str,
    severity: &'static str,
    summary: impl Into<String>,
    remedy: Option<&str>,
) -> Finding {
    Finding {
        id,
        severity,
        summary: summary.into(),
        remedy: remedy.map(Into::into),
    }
}

pub fn detector_limits(source: &str) -> Vec<String> {
    let mut limits = vec![
        "Only the HTML as served is inspected; tags injected later by a tag manager, consent tool or JavaScript are not visible.".to_string(),
        "Detection uses known script URLs and snippets, so self-hosted or renamed trackers can be missed.".to_string(),
        "This is a static check: it cannot confirm that events actually reach a vendor. Use the browser Network panel for that.".to_string(),
    ];
    if source == "server" {
        limits.push("The server fetches one public HTTPS page (no query string), follows at most 3 redirects on the same site, reads at most 1 MiB and stores nothing from it.".into());
    } else {
        limits.push("Pasted HTML is analysed in your browser and never uploaded.".into());
    }
    limits
}

pub fn build_report(source: &'static str, vendors: Vec<DetectedVendor>) -> DetectorReport {
    let mut findings = Vec::new();
    let has_slimlytics = vendors.iter().any(|vendor| vendor.id == "slimlytics");
    let analytics: Vec<&str> = vendors
        .iter()
        .filter(|vendor| vendor.category == "analytics")
        .map(|vendor| vendor.name.as_str())
        .collect();
    if vendors.is_empty() {
        findings.push(finding(
            "noTracker",
            "warn",
            "No known analytics or tracking tags were found in this page.",
            Some("If you expected one, it may be injected by a tag manager or only on other pages. Otherwise, add an analytics snippet to every page."),
        ));
    }
    if has_slimlytics {
        findings.push(finding(
            "slimlytics",
            "pass",
            "A Slimlytics tracker is installed.",
            Some("Sign in and run Settings → Collection → Installation check to verify the write key, proxy, CSP and ingestion."),
        ));
    }
    if analytics.len() > 1 {
        findings.push(finding(
            "multipleAnalytics",
            "warn",
            format!("{} analytics tools run on this page: {}.", analytics.len(), analytics.join(", ")),
            Some("Running several analytics tools slows the page and makes numbers disagree. Keep one source of truth."),
        ));
    }
    for vendor in vendors.iter().filter(|vendor| vendor.loader_count > 1) {
        findings.push(Finding {
            id: "duplicateTag",
            severity: "warn",
            summary: format!(
                "{} appears to be loaded {} times.",
                vendor.name, vendor.loader_count
            ),
            remedy: Some(
                "Duplicate loaders usually double-count page views. Remove all but one.".into(),
            ),
        });
    }
    if vendors
        .iter()
        .any(|vendor| vendor.id == "universalAnalytics")
    {
        findings.push(finding(
            "retiredVendor",
            "fail",
            "Universal Analytics stopped processing data in 2023; this tag collects nothing.",
            Some("Remove the analytics.js/ga.js snippet."),
        ));
    }
    if vendors.iter().any(|vendor| vendor.id == "gtm") {
        findings.push(finding(
            "tagManager",
            "info",
            "Google Tag Manager is present; tags it loads at runtime are not visible to this check.",
            Some("Use GTM Preview mode or the browser Network panel to see which tags fire."),
        ));
    }
    let cookie_vendors: Vec<&str> = vendors
        .iter()
        .filter(|vendor| !vendor.cookieless)
        .map(|vendor| vendor.name.as_str())
        .collect();
    if !cookie_vendors.is_empty() {
        findings.push(finding(
            "consent",
            "info",
            format!(
                "These tools typically set cookies or device identifiers: {}.",
                cookie_vendors.join(", ")
            ),
            Some("In many jurisdictions they need prior consent. Cookieless analytics avoids the banner for measurement."),
        ));
    }
    if findings.is_empty() {
        findings.push(finding(
            "detected",
            "info",
            "A known tracker signature was found.",
            Some("Verify page views in the browser Network panel."),
        ));
    }
    let cta = if has_slimlytics {
        Cta {
            headline: "Verify the full installation".into(),
            label: "Open the installation check".into(),
            href: "/app".into(),
        }
    } else if vendors.is_empty() {
        Cta {
            headline: "Add cookieless analytics in a minute".into(),
            label: "Create a free site".into(),
            href: "/register".into(),
        }
    } else {
        Cta {
            headline: "Measure without cookies or consent banners".into(),
            label: "Try Slimlytics alongside your current tools".into(),
            href: "/register".into(),
        }
    };
    DetectorReport {
        source,
        requested_url: None,
        final_url: None,
        vendors,
        findings,
        limits: detector_limits(source),
        cta,
    }
}

/// Parses user input such as `example.com/pricing` into a fetchable HTTPS URL without query
/// string or fragment (they can hold tokens and never affect detection).
pub fn public_check_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() || input.len() > 2048 {
        return Err("Enter a website address such as example.com.".into());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let mut url = Url::parse(&with_scheme).map_err(|_| "That is not a valid URL.".to_string())?;
    match url.scheme() {
        "https" => {}
        "http" => url
            .set_scheme("https")
            .map_err(|_| "That is not a valid URL.".to_string())?,
        _ => return Err("Only http and https websites can be checked.".into()),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with credentials are not checked.".into());
    }
    if url.port().is_some() {
        return Err("Only the default HTTPS port is checked.".into());
    }
    // Canonicalize before validating, rate limiting and constructing the fetch guard.
    if let Some(host) = url.host_str().and_then(|host| host.strip_suffix('.')) {
        let canonical = host.to_owned();
        url.set_host(Some(&canonical))
            .map_err(|_| "That is not a valid URL.".to_string())?;
    }
    match url.host() {
        Some(url::Host::Domain(domain)) if domain.contains('.') && !domain.ends_with('.') => {}
        _ => return Err("Enter a public domain name, not an IP address or local host.".into()),
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

fn is_html(content_type: Option<&str>) -> bool {
    let mime = content_type
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim();
    mime.eq_ignore_ascii_case("text/html") || mime.eq_ignore_ascii_case("application/xhtml+xml")
}

/// Fetches one page through `guard` and scans it. The body never leaves this function.
pub async fn scan_url(url: Url, guard: &FetchGuard) -> DetectorReport {
    let requested = url.to_string();
    let page = guarded_get_with_policy(url, guard, DETECTOR_MAX_BYTES, true).await;
    let mut report = match page {
        Ok(page)
            if page.status == 200
                && is_html(page.content_type.as_deref())
                && !page.body.trim().is_empty() =>
        {
            let mut report = build_report("server", detect_vendors(&page.body));
            if page.truncated {
                report.findings.retain(|finding| finding.id != "noTracker");
                report.findings.insert(
                    0,
                    finding(
                        "truncated",
                        "warn",
                        "Only part of this page was available within the 1 MiB limit.",
                        Some("Check the remaining source in smaller sections in your browser."),
                    ),
                );
            }
            report.final_url = Some(page.final_url.to_string());
            report
        }
        outcome => {
            let summary = match outcome {
                Ok(page) if page.status == 200 => {
                    "The response did not provide a non-empty HTML page.".to_string()
                }
                Ok(page) => format!("{} returned HTTP {}.", page.final_url, page.status),
                Err(error) => format!("Could not fetch the page: {error}."),
            };
            let mut report = build_report("server", Vec::new());
            report.findings = vec![Finding {
                id: "page",
                severity: "fail",
                summary,
                remedy: Some("The checker only fetches public HTTPS pages and follows at most 3 redirects on the same site. Paste the page source into the browser check instead.".into()),
            }];
            report.cta = Cta {
                headline: "Check the page source in your browser".into(),
                label: "Paste HTML instead".into(),
                href: "#paste".into(),
            };
            report
        }
    };
    report.requested_url = Some(requested);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(report: &DetectorReport) -> Vec<&str> {
        report.findings.iter().map(|finding| finding.id).collect()
    }

    #[test]
    fn amplitude_plugins_are_not_duplicate_loaders() {
        let sdk = r#"<script src="https://cdn.amplitude.com/libs/analytics-browser-2.0.0-min.js.gz"></script>"#;
        let plugin = r#"<script src="https://cdn.amplitude.com/libs/plugin-session-replay-browser-1.0.0-min.js.gz"></script>"#;
        assert_eq!(detect_vendors(&format!("{sdk}{plugin}"))[0].loader_count, 1);
        assert_eq!(detect_vendors(&format!("{sdk}{sdk}"))[0].loader_count, 2);
    }

    #[test]
    fn separates_google_ads_and_ga4() {
        let ads = r#"<script src="https://www.googletagmanager.com/gtag/js?id=AW-123456"></script><script>gtag('config', 'AW-123456')</script>"#;
        let vendors = detect_vendors(ads);
        assert_eq!(vendors.len(), 1);
        assert_eq!(vendors[0].category, "advertising");
        let ga = r#"<script src="https://www.googletagmanager.com/gtag/js?id=G-TEST123"></script>"#;
        let mixed = build_report("server", detect_vendors(&format!("{ads}{ga}")));
        assert_eq!(mixed.vendors.len(), 2);
        assert!(!ids(&mixed).contains(&"duplicateTag"));
        assert!(!ids(&mixed).contains(&"multipleAnalytics"));
    }

    #[test]
    fn ignores_inert_markup() {
        assert!(detect_vendors(
            r#"<textarea>data-write-key="example"</textarea>
            <template><script src="https://plausible.io/js/script.js"></script></template>
            &lt;script src="matomo.js"&gt;<script type="application/json">"posthog.init("</script>"#
        )
        .is_empty());
    }

    #[test]
    fn detects_vendors_with_evidence_and_no_page_text() {
        let html = r#"<html><head>
            <script async src="https://www.googletagmanager.com/gtag/js?id=G-SECRET123"></script>
            <script>gtag('config', 'G-SECRET123');</script>
            <script defer data-domain="x.com" src="https://plausible.io/js/script.js"></script>
            </head><body><input name="email" value="person@example.com"></body></html>"#;
        let vendors = detect_vendors(html);
        let found: Vec<&str> = vendors.iter().map(|vendor| vendor.id.as_str()).collect();
        assert_eq!(found, ["ga4", "plausible"]);
        let report = build_report("server", vendors);
        let json = serde_json::to_string(&report).unwrap();
        assert!(!json.contains("SECRET123"), "{json}");
        assert!(!json.contains("person@example.com"), "{json}");
        assert!(ids(&report).contains(&"multipleAnalytics"));
        assert!(ids(&report).contains(&"consent"));
        assert_eq!(report.cta.href, "/register");
    }

    #[test]
    fn duplicate_loaders_and_retired_tags_are_flagged() {
        let mixed = detect_vendors(
            r#"<script src="//google-analytics.com/analytics.js"></script><script src="//google-analytics.com/ga.js"></script>"#,
        );
        assert_eq!(mixed[0].loader_count, 2);
        let tag = r#"<script src="https://www.google-analytics.com/analytics.js"></script>"#;
        let report = build_report("server", detect_vendors(&format!("{tag}{tag}")));
        assert_eq!(report.vendors[0].loader_count, 2);
        assert!(ids(&report).contains(&"duplicateTag"));
        assert!(ids(&report).contains(&"retiredVendor"));
    }

    #[test]
    fn commented_out_tags_are_not_installations() {
        let report = build_report(
            "browser",
            detect_vendors(r#"<!-- <script src="https://static.hotjar.com/c/x.js"></script> -->"#),
        );
        assert!(report.vendors.is_empty());
        assert_eq!(ids(&report), ["noTracker"]);
        assert_eq!(report.cta.href, "/register");
        assert!(report
            .limits
            .iter()
            .any(|limit| limit.contains("never uploaded")));
    }

    #[test]
    fn slimlytics_install_points_to_the_full_installation_check() {
        let report = build_report(
            "server",
            detect_vendors(r#"<script async src="/t.js" data-write-key="k"></script>"#),
        );
        assert!(ids(&report).contains(&"slimlytics"));
        assert!(!ids(&report).contains(&"consent"));
        assert_eq!(report.cta.href, "/app");
    }

    #[test]
    fn public_urls_are_normalized_and_unsafe_input_is_refused() {
        assert_eq!(
            public_check_url(" example.com/pricing?token=abc#x ")
                .unwrap()
                .as_str(),
            "https://example.com/pricing"
        );
        assert_eq!(
            public_check_url("http://example.com").unwrap().as_str(),
            "https://example.com/"
        );
        for bad in [
            "",
            "ftp://example.com",
            "https://user:pw@example.com",
            "https://example.com:8443/",
            "localhost",
            "localhost.",
            "example.com..",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://169.254.169.254/",
        ] {
            assert!(public_check_url(bad).is_err(), "{bad}");
        }
        assert!(public_check_url(&format!("example.com/{}", "a".repeat(2100))).is_err());
    }

    #[test]
    fn rejects_transition_addresses() {
        for ip in ["64:ff9b::7f00:1", "2002:7f00:1::", "::10.0.0.1", "fec0::1"] {
            let url = Url::parse(&format!("https://[{ip}]/")).unwrap();
            let host = ip.parse::<std::net::Ipv6Addr>().unwrap().to_string();
            assert!(
                super::super::validate_destination(&url, &FetchGuard::for_site(&host)).is_err()
            );
        }
    }

    #[test]
    fn signatures_are_lowercase_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for signature in signatures() {
            assert!(seen.insert(signature.id.clone()), "{}", signature.id);
            assert!(!signature.patterns.is_empty() && !signature.loaders.is_empty());
            for pattern in signature.patterns.iter().chain(&signature.loaders) {
                assert_eq!(pattern, &pattern.to_ascii_lowercase());
            }
        }
    }

    async fn serve(responses: Vec<String>) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0u8; 4096];
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(!buffer[..n].contains(&b'?'), "forwarded a redirect query");
                let response = response.replace("{port}", &port.to_string());
                socket.write_all(response.as_bytes()).await.unwrap();
                let _ = socket.shutdown().await;
            }
        });
        port
    }

    #[tokio::test]
    async fn root_dot_uses_canonical_host_for_guard_and_fetch() {
        let mut url = public_check_url("example.com./home").unwrap();
        let guard = FetchGuard::for_site(url.host_str().unwrap());
        super::super::validate_destination(&url, &guard).unwrap();
        assert_eq!(url.host_str(), Some("example.com"));
        // Substitute only the transport destination for the local fixture.
        let port = serve(vec![
            "HTTP/1.1 200 OK\r\nContent-Type: Text/HTML; charset=UTF-8\r\nConnection: close\r\n\r\n<html></html>".into(),
        ])
        .await;
        url.set_scheme("http").unwrap();
        url.set_host(Some("localhost")).unwrap();
        url.set_port(Some(port)).unwrap();
        let report = scan_url(url, &FetchGuard::loopback_for_tests("localhost")).await;
        assert_eq!(ids(&report), ["noTracker"]);
    }

    #[tokio::test]
    async fn scan_url_requires_an_html_response() {
        for (mime, expected) in [
            ("text/plain", "page"),
            ("application/json", "page"),
            ("text/html-fake", "page"),
            ("application/xhtml+xml", "noTracker"),
        ] {
            let port = serve(vec![format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nConnection: close\r\n\r\n<html></html>"
            )])
            .await;
            let report = scan_url(
                Url::parse(&format!("http://localhost:{port}/")).unwrap(),
                &FetchGuard::loopback_for_tests("localhost"),
            )
            .await;
            assert_eq!(ids(&report), [expected], "{mime}");
            if expected == "page" {
                assert!(report.findings[0].summary.contains("HTML"));
                assert_eq!(report.cta.href, "#paste");
            }
        }
    }

    #[tokio::test]
    async fn scan_url_follows_a_same_site_redirect_and_reports_vendors() {
        let body = r#"<script src="https://cdn.usefathom.com/script.js"></script>"#;
        let port = serve(vec![
            "HTTP/1.1 301 Moved\r\nLocation: http://localhost:{port}/home?session=fixture#private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()),
        ])
        .await;
        let report = scan_url(
            Url::parse(&format!("http://localhost:{port}/")).unwrap(),
            &FetchGuard::loopback_for_tests("localhost"),
        )
        .await;
        assert_eq!(report.vendors[0].id, "fathom");
        assert!(report.final_url.unwrap().ends_with("/home"));
        assert!(!serde_json::to_string(&report.findings)
            .unwrap()
            .contains("<script"));
    }

    #[tokio::test]
    async fn scan_url_refuses_redirects_to_private_addresses() {
        let port = serve(vec![
            "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        ])
        .await;
        let report = scan_url(
            Url::parse(&format!("http://localhost:{port}/")).unwrap(),
            &FetchGuard::loopback_for_tests("localhost"),
        )
        .await;
        assert!(report.vendors.is_empty());
        assert_eq!(ids(&report), ["page"]);
        assert_eq!(report.findings[0].severity, "fail");
        assert!(report.findings[0].summary.contains("redirect"));
        assert_eq!(report.cta.href, "#paste");
    }

    #[tokio::test]
    async fn scan_url_refuses_non_public_hosts_without_connecting() {
        let report = scan_url(
            Url::parse("https://10.1.2.3/").unwrap(),
            &FetchGuard::for_site("10.1.2.3"),
        )
        .await;
        assert_eq!(ids(&report), ["page"]);
        assert!(report.findings[0].summary.contains("not a public address"));
    }
}
