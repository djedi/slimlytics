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
    ("claude-searchbot", "Claude-SearchBot", "ai-crawler"),
    ("grokbot", "GrokBot", "ai-crawler"),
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

/// The AI assistants reported individually, in display order.
pub const AI_PLATFORMS: &[&str] = &[
    "ChatGPT",
    "Claude",
    "Perplexity",
    "Gemini",
    "Copilot",
    "Grok",
];

/// Why an assistant's crawler fetched a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrawlPurpose {
    /// Indexing for the assistant's search / answer retrieval.
    Search,
    /// Collecting content for model training.
    Training,
    /// Fetching a page live on behalf of a user's request.
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiCrawlerRole {
    pub platform: &'static str,
    pub purpose: CrawlPurpose,
}

/// The assistant and purpose behind a stored `automation_name`. AI crawlers that do not feed a
/// single assistant (CCBot, Bytespider, ...) return `None` so they are reported as unattributed.
pub fn ai_crawler_role(automation_name: &str) -> Option<AiCrawlerRole> {
    use CrawlPurpose::*;
    let (platform, purpose) = match automation_name {
        "OAI-SearchBot" => ("ChatGPT", Search),
        "GPTBot" => ("ChatGPT", Training),
        "ChatGPT-User" => ("ChatGPT", Agent),
        "Claude-SearchBot" => ("Claude", Search),
        "ClaudeBot" => ("Claude", Training),
        "Claude-User" => ("Claude", Agent),
        "PerplexityBot" => ("Perplexity", Search),
        "Perplexity-User" => ("Perplexity", Agent),
        "Google-Extended" => ("Gemini", Training),
        "GrokBot" => ("Grok", Search),
        _ => return None,
    };
    Some(AiCrawlerRole { platform, purpose })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Ai,
    Search,
    Direct,
    Other,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Ai => "ai",
            SourceKind::Search => "search",
            SourceKind::Direct => "direct",
            SourceKind::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferralSource {
    pub kind: SourceKind,
    pub name: &'static str,
}

const AI_REFERRERS: &[(&str, &str)] = &[
    ("chatgpt.com", "ChatGPT"),
    ("chat.openai.com", "ChatGPT"),
    ("chatgpt", "ChatGPT"),
    ("openai", "ChatGPT"),
    ("claude.ai", "Claude"),
    ("claude", "Claude"),
    ("perplexity.ai", "Perplexity"),
    ("perplexity", "Perplexity"),
    ("gemini.google.com", "Gemini"),
    ("bard.google.com", "Gemini"),
    ("gemini", "Gemini"),
    ("copilot.microsoft.com", "Copilot"),
    ("copilot.cloud.microsoft", "Copilot"),
    ("copilot", "Copilot"),
    ("grok.com", "Grok"),
    ("grok", "Grok"),
    ("you.com", "Other AI"),
    ("phind.com", "Other AI"),
    ("poe.com", "Other AI"),
    ("chat.deepseek.com", "Other AI"),
    ("deepseek", "Other AI"),
    ("meta.ai", "Other AI"),
    ("chat.mistral.ai", "Other AI"),
];

const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("google", "Google"),
    ("bing", "Bing"),
    ("duckduckgo", "DuckDuckGo"),
    ("ddg", "DuckDuckGo"),
    ("yahoo", "Yahoo"),
    ("yandex", "Yandex"),
    ("baidu", "Baidu"),
    ("ecosia", "Ecosia"),
    ("brave", "Brave"),
    ("startpage", "Startpage"),
    ("kagi", "Kagi"),
    ("qwant", "Qwant"),
    ("naver", "Naver"),
    ("seznam", "Seznam"),
];

fn normalise_host(value: &str) -> String {
    let v = value.trim().trim_end_matches('.').to_ascii_lowercase();
    v.strip_prefix("www.").map(str::to_owned).unwrap_or(v)
}

/// The search engine a host belongs to: `<engine>.<tld>`, `<engine>.co.<cc>`, `<engine>.com.<cc>`,
/// optionally behind a `www.`/`search.`/`html.`/`lite.`/`m.` label. Lookalikes such as
/// `google.evil.example` do not match.
fn search_engine(host: &str) -> Option<&'static str> {
    let host = ["search.", "html.", "lite.", "m."]
        .iter()
        .find_map(|p| host.strip_prefix(p))
        .unwrap_or(host);
    let (label, rest) = host.split_once('.').unwrap_or((host, ""));
    let name = SEARCH_ENGINES.iter().find(|(k, _)| *k == label)?.1;
    let suffix_ok = rest.is_empty()
        || ["com", "org", "net", "ru", "cz"].contains(&rest)
        || (rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_lowercase()))
        || rest
            .strip_prefix("co.")
            .or_else(|| rest.strip_prefix("com."))
            .is_some_and(|cc| cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_lowercase()));
    suffix_ok.then_some(name)
}

fn lookup(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// Classify a session's first page view by referrer host and `utm_source`: an AI assistant,
/// a traditional search engine, direct (neither present) or other. Assistants win over search
/// so `gemini.google.com` is Gemini, and a tagged assistant link (ChatGPT appends
/// `utm_source=chatgpt.com`) counts even when the browser dropped the referrer.
pub fn referral_source(referrer_host: Option<&str>, utm_source: Option<&str>) -> ReferralSource {
    let host = referrer_host.map(normalise_host).filter(|h| !h.is_empty());
    let source = utm_source.map(normalise_host).filter(|s| !s.is_empty());
    let keys = [host.as_deref(), source.as_deref()];
    if let Some(name) = keys.iter().flatten().find_map(|k| lookup(AI_REFERRERS, k)) {
        return ReferralSource {
            kind: SourceKind::Ai,
            name,
        };
    }
    if let Some(name) = keys.iter().flatten().find_map(|k| search_engine(k)) {
        return ReferralSource {
            kind: SourceKind::Search,
            name,
        };
    }
    if host.is_none() && source.is_none() {
        return ReferralSource {
            kind: SourceKind::Direct,
            name: "Direct",
        };
    }
    ReferralSource {
        kind: SourceKind::Other,
        name: "Other",
    }
}

/// Crawls below this are too few to judge a crawl-to-referral imbalance.
pub const CRAWL_GAP_MIN_CRAWLS: i64 = 50;
/// Fewer than one referred session per this many crawls is flagged.
pub const CRAWL_GAP_RATIO: i64 = 50;

/// Whether an assistant crawls often but sends few human visitors back.
pub fn crawl_referral_gap(crawls: i64, referral_sessions: i64) -> bool {
    crawls >= CRAWL_GAP_MIN_CRAWLS && referral_sessions.saturating_mul(CRAWL_GAP_RATIO) < crawls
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
