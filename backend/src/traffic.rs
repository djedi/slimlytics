use dashmap::DashMap;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use woothee::parser::Parser;

/// Classify traffic and extract automation metadata in a single pass.
pub fn classify_traffic(
    user_agent: &str,
    ip: IpAddr,
    internal: &[IpAddr],
) -> (&'static str, Option<AutomationMetadata>) {
    if internal.contains(&ip) {
        return ("internal", None);
    }
    let ua = user_agent.to_ascii_lowercase();
    if let Some(meta) = automation_for_lower(&ua, ip) {
        return ("bot", Some(meta));
    }
    if ["bot", "spider", "crawler", "headless", "preview"]
        .iter()
        .any(|v| ua.contains(v))
    {
        ("bot", None)
    } else {
        ("human", None)
    }
}

pub fn traffic_class(user_agent: &str, ip: IpAddr, internal: &[IpAddr]) -> &'static str {
    classify_traffic(user_agent, ip, internal).0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutomationMetadata {
    pub name: &'static str,
    pub category: &'static str,
}

/// Known automated agents, matched case-insensitively against the lowercased user agent.
/// Order matters: more specific products come before generic ones.
/// Needles MUST be lowercase ASCII.
const AGENTS: &[(&str, &str, &str)] = &[
    ("oai-searchbot", "OAI-SearchBot", "ai-crawler"),
    ("chatgpt-user", "ChatGPT-User", "ai-crawler"),
    ("gptbot", "GPTBot", "ai-crawler"),
    ("claudebot", "ClaudeBot", "ai-crawler"),
    ("claude-user", "Claude-User", "ai-crawler"),
    ("perplexitybot", "PerplexityBot", "ai-crawler"),
    ("perplexity-user", "Perplexity-User", "ai-crawler"),
    ("google-extended", "Google-Extended", "ai-crawler"),
    ("bytespider", "Bytespider", "ai-crawler"),
    ("meta-externalagent", "Meta", "ai-crawler"),
    ("ccbot", "CCBot", "ai-crawler"),
    ("amazonbot", "Amazonbot", "ai-crawler"),
    ("adsbot-google", "Google Ads", "crawler"),
    ("mediapartners-google", "Google Ads", "crawler"),
    ("google-inspectiontool", "Googlebot", "crawler"),
    ("googleother", "Googlebot", "crawler"),
    ("googlebot", "Googlebot", "crawler"),
    ("google-read-aloud", "Google Read Aloud", "crawler"),
    ("feedfetcher-google", "Google Feedfetcher", "crawler"),
    ("bingbot", "Bingbot", "crawler"),
    ("bingpreview", "Bingbot", "crawler"),
    ("facebookexternalhit", "Meta", "crawler"),
    ("meta-externalfetcher", "Meta", "crawler"),
    ("facebookcatalog", "Meta", "crawler"),
    ("applebot", "Applebot", "crawler"),
    ("duckduckbot", "DuckDuckBot", "crawler"),
    ("baiduspider", "Baiduspider", "crawler"),
    ("yandexbot", "YandexBot", "crawler"),
    ("twitterbot", "Twitterbot", "crawler"),
    ("linkedinbot", "LinkedInBot", "crawler"),
    ("slackbot", "Slackbot", "crawler"),
    ("discordbot", "Discordbot", "crawler"),
    ("ahrefsbot", "AhrefsBot", "seo"),
    ("semrushbot", "SemrushBot", "seo"),
    ("mj12bot", "MJ12bot", "seo"),
    ("dotbot", "DotBot", "seo"),
    ("petalbot", "PetalBot", "seo"),
];

fn automation_metadata_lower(ua_lower: &str) -> Option<AutomationMetadata> {
    AGENTS
        .iter()
        .find(|(needle, _, _)| ua_lower.contains(needle))
        .map(|&(_, name, category)| AutomationMetadata { name, category })
}

pub fn automation_metadata(user_agent: &str) -> Option<AutomationMetadata> {
    automation_metadata_lower(&user_agent.to_ascii_lowercase())
}

const fn ipv4_mask(bits: u32) -> u32 {
    if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    }
}

const fn ipv6_mask(bits: u32) -> u128 {
    if bits == 0 {
        0
    } else {
        u128::MAX << (128 - bits)
    }
}

const fn v4_net(
    a: u8,
    b: u8,
    c: u8,
    d: u8,
    bits: u32,
    name: &'static str,
) -> (u32, u32, &'static str) {
    let mask = ipv4_mask(bits);
    let base = u32::from_be_bytes([a, b, c, d]) & mask;
    (base, mask, name)
}

const fn v6_net(segs: [u16; 8], bits: u32, name: &'static str) -> (u128, u128, &'static str) {
    let mask = ipv6_mask(bits);
    let base = Ipv6Addr::new(
        segs[0], segs[1], segs[2], segs[3], segs[4], segs[5], segs[6], segs[7],
    )
    .to_bits()
        & mask;
    (base, mask, name)
}

/// Published crawler networks whose fetchers frequently send stock browser user agents
/// (ad review, link previews, rendering). Traffic from these ranges is never a site visitor.
const CRAWLER_NETWORKS_V4: &[(u32, u32, &str)] = &[
    v4_net(66, 249, 64, 0, 19, "Google (network)"),
    v4_net(66, 102, 0, 0, 20, "Google (network)"),
    v4_net(57, 141, 0, 0, 24, "Meta (network)"),
    v4_net(69, 63, 176, 0, 20, "Meta (network)"),
    v4_net(66, 220, 144, 0, 20, "Meta (network)"),
    v4_net(173, 252, 64, 0, 18, "Meta (network)"),
    v4_net(157, 55, 39, 0, 24, "Bing (network)"),
    v4_net(207, 46, 13, 0, 24, "Bing (network)"),
    v4_net(40, 77, 167, 0, 24, "Bing (network)"),
];

const CRAWLER_NETWORKS_V6: &[(u128, u128, &str)] = &[
    v6_net(
        [0x2001, 0x4860, 0x4801, 0, 0, 0, 0, 0],
        48,
        "Google (network)",
    ),
    v6_net([0x2a03, 0x2880, 0, 0, 0, 0, 0, 0], 32, "Meta (network)"),
];

fn crawler_network_for(ip: IpAddr) -> Option<&'static str> {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(v4) => {
            let bits = u32::from(Ipv4Addr::from(v4.octets()));
            CRAWLER_NETWORKS_V4
                .iter()
                .find(|&&(base, mask, _)| bits & mask == base)
                .map(|&(_, _, name)| name)
        }
        IpAddr::V6(v6) => {
            let bits = v6.to_bits();
            CRAWLER_NETWORKS_V6
                .iter()
                .find(|&&(base, mask, _)| bits & mask == base)
                .map(|&(_, _, name)| name)
        }
    }
}

fn automation_for_lower(ua_lower: &str, ip: IpAddr) -> Option<AutomationMetadata> {
    automation_metadata_lower(ua_lower).or_else(|| {
        crawler_network_for(ip).map(|name| AutomationMetadata {
            name,
            category: "crawler",
        })
    })
}

/// Identify automation by product name first, then by published crawler network.
pub fn automation_for(user_agent: &str, ip: IpAddr) -> Option<AutomationMetadata> {
    automation_for_lower(&user_agent.to_ascii_lowercase(), ip)
}

#[derive(Clone)]
pub struct RateLimiter {
    hits: Arc<DashMap<String, (Instant, u32)>>,
    limit: u32,
    window: Duration,
    created_at: Instant,
    last_prune_secs: Arc<AtomicU64>,
}
impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            hits: Default::default(),
            limit,
            window,
            created_at: Instant::now(),
            last_prune_secs: Arc::new(AtomicU64::new(0)),
        }
    }
    pub fn check(&self, key: &str) -> bool {
        let now = Instant::now();
        if self.hits.len() > 10_000 {
            let elapsed = now.duration_since(self.created_at).as_secs();
            let last = self.last_prune_secs.load(Ordering::Relaxed);
            if elapsed.saturating_sub(last) >= 10
                && self
                    .last_prune_secs
                    .compare_exchange(last, elapsed, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                self.hits
                    .retain(|_, (start, _)| now.duration_since(*start) < self.window);
            }
        }
        if let Some(mut entry) = self.hits.get_mut(key) {
            if now.duration_since(entry.0) >= self.window {
                *entry = (now, 0);
            }
            entry.1 += 1;
            return entry.1 <= self.limit;
        }
        let mut entry = self.hits.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= self.limit
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientMetadata {
    pub browser: String,
    pub browser_version: Option<String>,
    pub os: String,
    pub os_version: Option<String>,
    pub device_type: &'static str,
}

pub fn client_metadata(user_agent: &str) -> ClientMetadata {
    let parsed = Parser::new().parse(user_agent);
    let value = |raw: &str| (raw != "UNKNOWN" && !raw.is_empty()).then(|| raw.to_owned());
    ClientMetadata {
        browser: parsed
            .as_ref()
            .and_then(|result| value(result.name))
            .unwrap_or_else(|| "Other".into()),
        browser_version: parsed.as_ref().and_then(|result| value(result.version)),
        os: parsed
            .as_ref()
            .and_then(|result| value(result.os))
            .unwrap_or_else(|| "Other".into()),
        os_version: parsed
            .as_ref()
            .and_then(|result| value(result.os_version.as_ref())),
        device_type: match parsed.as_ref().map(|result| result.category) {
            Some("smartphone" | "mobilephone") => "mobile",
            Some("tablet") => "tablet",
            _ => "desktop",
        },
    }
}

/// Reason a browser-collected event that passed [`traffic_class`] as human is still automated,
/// as stored in `events.bot_reason`. Browser collection only: server ingestion forwards
/// access-log user agents such as a mobile app's HTTP client, which are legitimately
/// unrecognised.
pub fn browser_bot_reason(client: &ClientMetadata, webdriver: bool) -> Option<&'static str> {
    if webdriver {
        return Some("webdriver");
    }
    // A page running the tracker is a browser, so a user agent naming neither a browser nor an
    // operating system (including an empty one) is a scripted client.
    (client.browser == "Other" && client.os == "Other").then_some("unparseable-ua")
}

pub fn origin_allowed(origin: Option<&str>, allowed: &[String]) -> bool {
    origin.is_some_and(|value| allowed.iter().any(|allowed| allowed == value))
}

/// Allow collection when Origin matches, or when Origin is absent but Referer is an allowlisted origin.
/// Some mobile browsers omit Origin on same-origin beacon/fetch while still sending Referer.
pub fn collection_origin_allowed(
    origin: Option<&str>,
    referer: Option<&str>,
    allowed: &[String],
) -> bool {
    if origin_allowed(origin, allowed) {
        return true;
    }
    if origin.is_some() {
        return false;
    }
    referer
        .and_then(|value| url::Url::parse(value).ok())
        .and_then(|url| {
            url.host_str()?;
            Some(url.origin().ascii_serialization())
        })
        .is_some_and(|ref_origin| allowed.iter().any(|item| item == &ref_origin))
}

/// Cloud and hosting providers' autonomous systems: visits from them are almost always
/// scripted (scrapers, form bots, uptime checks). Content delivery and privacy-relay networks
/// (Cloudflare, Akamai, Fastly, Apple) are deliberately absent: iCloud Private Relay and similar
/// services send real people's traffic through them.
const HOSTING_ASNS: &[(u32, &str)] = &[
    (16509, "Amazon AWS"),
    (14618, "Amazon AWS"),
    (8987, "Amazon AWS"),
    (396982, "Google Cloud"),
    (19527, "Google Cloud"),
    (8075, "Microsoft Azure"),
    (14061, "DigitalOcean"),
    (24940, "Hetzner"),
    (213230, "Hetzner"),
    (16276, "OVH"),
    (63949, "Akamai Linode"),
    (20473, "Vultr"),
    (31898, "Oracle Cloud"),
    (45102, "Alibaba Cloud"),
    (37963, "Alibaba Cloud"),
    (132203, "Tencent Cloud"),
    (45090, "Tencent Cloud"),
    (51167, "Contabo"),
    (12876, "Scaleway"),
    (60781, "Leaseweb"),
    (16265, "Leaseweb"),
    (9009, "M247"),
    (62567, "DigitalOcean"),
    (36352, "ColoCrossing"),
    (46606, "Unified Layer"),
    (26496, "GoDaddy"),
    (29802, "HiVelocity"),
    (40021, "Contabo"),
    (197540, "netcup"),
    (8100, "QuadraNet"),
];

/// The hosting provider an autonomous system belongs to, if it is a cloud or hosting network:
/// a known hosting ASN, or an organisation name that says so. `None` for consumer, mobile,
/// corporate and content-delivery networks.
pub fn hosting_network(asn: Option<u32>, organization: Option<&str>) -> Option<String> {
    if let Some((_, name)) = asn.and_then(|asn| HOSTING_ASNS.iter().find(|(n, _)| *n == asn)) {
        return Some((*name).to_owned());
    }
    let organization = organization?;
    let lower = organization.to_ascii_lowercase();
    let relay = ["cloudflare", "akamai technologies", "fastly", "apple"];
    if relay.iter().any(|name| lower.contains(name)) {
        return None;
    }
    [
        "hosting",
        "data center",
        "datacenter",
        "server",
        "colocation",
        "cloud computing",
        "vps",
    ]
    .iter()
    .any(|word| lower.contains(word))
    .then(|| organization.to_owned())
}
