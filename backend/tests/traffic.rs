use slimlytics_backend::traffic::{
    automation_for, automation_metadata, browser_bot_reason, client_metadata,
    collection_origin_allowed, origin_allowed, traffic_class, RateLimiter,
};
use std::{net::IpAddr, time::Duration};

#[test]
fn origin_must_exactly_match_allowlist() {
    let allowed = vec!["https://example.com".to_string()];
    assert!(origin_allowed(Some("https://example.com"), &allowed));
    assert!(!origin_allowed(Some("https://evil.example"), &allowed));
    assert!(!origin_allowed(None, &allowed));
}

#[test]
fn identifies_ai_crawlers_by_product() {
    let automation = automation_metadata(
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; GPTBot/1.1",
    )
    .unwrap();
    assert_eq!(automation.name, "GPTBot");
    assert_eq!(automation.category, "ai-crawler");

    let automation = automation_metadata("ClaudeBot/1.0").unwrap();
    assert_eq!(automation.name, "ClaudeBot");
    assert_eq!(automation.category, "ai-crawler");
}

#[test]
fn collection_allows_missing_origin_when_referer_matches() {
    let allowed = vec!["https://example.com".to_string()];
    assert!(collection_origin_allowed(
        None,
        Some("https://example.com/pricing"),
        &allowed
    ));
    assert!(!collection_origin_allowed(
        None,
        Some("https://evil.example/"),
        &allowed
    ));
    assert!(!collection_origin_allowed(
        Some("https://evil.example"),
        Some("https://example.com/"),
        &allowed
    ));
    assert!(collection_origin_allowed(
        Some("https://example.com"),
        None,
        &allowed
    ));
}

#[test]
fn classifies_bots_and_internal_addresses() {
    let internal: IpAddr = "10.0.0.1".parse().unwrap();
    assert_eq!(
        traffic_class("Googlebot", "1.1.1.1".parse().unwrap(), &[]),
        "bot"
    );
    assert_eq!(traffic_class("Mozilla", internal, &[internal]), "internal");
    assert_eq!(
        traffic_class("Mozilla", "1.1.1.1".parse().unwrap(), &[]),
        "human"
    );
}

#[test]
fn extracts_coarse_client_metadata() {
    let metadata = client_metadata(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
         AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
    );
    assert_eq!(metadata.browser, "Chrome");
    assert_eq!(metadata.browser_version.as_deref(), Some("126.0.0.0"));
    assert_eq!(metadata.os, "Mac OSX");
    assert_eq!(metadata.device_type, "desktop");
}

#[test]
fn rate_limiter_rejects_over_limit() {
    let limiter = RateLimiter::new(2, Duration::from_secs(60));
    assert!(limiter.check("key"));
    assert!(limiter.check("key"));
    assert!(!limiter.check("key"));
}

#[test]
fn referer_fallback_keeps_the_port_when_matching_origins() {
    let allowed = vec!["http://localhost:3000".to_string()];
    assert!(slimlytics_backend::traffic::collection_origin_allowed(
        None,
        Some("http://localhost:3000/page?x=1"),
        &allowed
    ));
    assert!(!slimlytics_backend::traffic::collection_origin_allowed(
        None,
        Some("http://localhost:4000/page"),
        &allowed
    ));
}

const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36";

#[test]
fn identifies_search_social_and_seo_crawlers_by_product() {
    let cases = [
        ("facebookexternalhit/1.1 (+http://www.facebook.com/externalhit_uatext.php)", "Meta", "crawler"),
        ("meta-externalagent/1.1 (+https://developers.facebook.com/docs/sharing/webmasters/crawler)", "Meta", "ai-crawler"),
        ("AdsBot-Google (+http://www.google.com/adsbot.html)", "Google Ads", "crawler"),
        ("Mozilla/5.0 (compatible; Google-InspectionTool/1.0)", "Googlebot", "crawler"),
        ("Mozilla/5.0 (compatible; Baiduspider/2.0; +http://www.baidu.com/search/spider.html)", "Baiduspider", "crawler"),
        ("Mozilla/5.0 (compatible; YandexBot/3.0)", "YandexBot", "crawler"),
        ("Mozilla/5.0 (compatible; AhrefsBot/7.0)", "AhrefsBot", "seo"),
        ("Mozilla/5.0 (compatible; SemrushBot/7~bl)", "SemrushBot", "seo"),
        ("Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17 Safari/605.1.15 (Applebot/0.1)", "Applebot", "crawler"),
        ("Mozilla/5.0 (compatible; bingbot/2.0)", "Bingbot", "crawler"),
    ];
    for (ua, name, category) in cases {
        let found = automation_metadata(ua).unwrap_or_else(|| panic!("missed {ua}"));
        assert_eq!((found.name, found.category), (name, category), "{ua}");
    }
}

#[test]
fn flags_crawler_networks_that_send_browser_user_agents() {
    // Google ad-review and preview fetchers often send a stock Chrome user agent.
    for ip in ["66.249.89.103", "66.249.64.40", "66.102.8.169"] {
        let found = automation_for(CHROME_UA, ip.parse().unwrap()).unwrap();
        assert_eq!(found.name, "Google (network)", "{ip}");
        assert_eq!(traffic_class(CHROME_UA, ip.parse().unwrap(), &[]), "bot");
    }
    // Meta ad-review crawlers arriving with a facebook.com referrer.
    let found = automation_for(CHROME_UA, "57.141.0.62".parse().unwrap()).unwrap();
    assert_eq!(found.name, "Meta (network)");
    assert_eq!(found.category, "crawler");
    // IPv6 Googlebot range.
    assert!(automation_for(CHROME_UA, "2001:4860:4801:10::1".parse().unwrap()).is_some());
}

#[test]
fn network_detection_leaves_real_visitors_alone() {
    for ip in [
        "203.0.113.10",
        "198.51.100.7",
        "66.250.1.1",
        "57.142.0.1",
        "8.8.8.8",
    ] {
        assert!(
            automation_for(CHROME_UA, ip.parse().unwrap()).is_none(),
            "{ip}"
        );
        assert_eq!(
            traffic_class(CHROME_UA, ip.parse().unwrap(), &[]),
            "human",
            "{ip}"
        );
    }
}

#[test]
fn product_name_wins_over_network_and_internal_wins_over_all() {
    let ip: IpAddr = "66.249.66.1".parse().unwrap();
    assert_eq!(
        automation_for("Googlebot/2.1", ip).unwrap().name,
        "Googlebot"
    );
    assert_eq!(traffic_class(CHROME_UA, ip, &[ip]), "internal");
}

#[test]
fn http_client_user_agents_without_bot_markers_are_human() {
    // Server-confirmed events often carry an app's HTTP client user agent.
    let ip: IpAddr = "203.0.113.20".parse().unwrap();
    for ua in [
        "Dart/3.13 (dart:io)",
        "okhttp/4.12.0",
        "python-requests/2.32",
    ] {
        assert_eq!(traffic_class(ua, ip, &[]), "human", "{ua}");
    }
    assert_eq!(traffic_class("SomeApp-Preview/1.0", ip, &[]), "bot");
}

#[test]
fn flags_browser_events_from_webdriver_or_unrecognisable_user_agents() {
    let chrome = client_metadata(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36",
    );
    assert_eq!(browser_bot_reason(&chrome, false), None);
    assert_eq!(browser_bot_reason(&chrome, true), Some("webdriver"));
    for scripted in ["", "ScrapeClient/1.0", "Mozilla/5.0"] {
        assert_eq!(
            browser_bot_reason(&client_metadata(scripted), false),
            Some("unparseable-ua"),
            "{scripted:?}"
        );
    }
    // A recognised operating system with an unknown browser is not enough.
    let unknown_browser =
        client_metadata("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) NewBrowser/1.0");
    assert_eq!(unknown_browser.browser, "Other");
    assert_eq!(browser_bot_reason(&unknown_browser, false), None);
}

/// Contract with `tracker/src/react-native.ts`: Android's default `okhttp` user agent would be
/// recorded as automated, so the integration names the operating system itself.
#[test]
fn react_native_integration_user_agents_are_people_on_a_known_system() {
    let ip: IpAddr = "203.0.113.20".parse().unwrap();
    assert_eq!(
        browser_bot_reason(&client_metadata("okhttp/4.12.0"), false),
        Some("unparseable-ua")
    );
    for (system, os) in [
        ("iPhone; CPU iPhone OS 18_2 like Mac OS X", "iPhone"),
        ("iPad; CPU OS 18_2 like Mac OS X", "iPad"),
        ("Linux; Android 15", "Android"),
    ] {
        let ua = format!("SlimlyticsReactNative/1.4.0 ({system})");
        let client = client_metadata(&ua);
        assert_eq!(traffic_class(&ua, ip, &[]), "human", "{ua}");
        assert_eq!(browser_bot_reason(&client, false), None, "{ua}");
        assert_eq!(client.os, os, "{ua}");
        assert_eq!(client.device_type, "mobile", "{ua}");
    }
}

#[test]
fn hosting_networks_are_recognised_but_relays_are_not() {
    use slimlytics_backend::traffic::hosting_network;
    assert_eq!(
        hosting_network(Some(16509), None).as_deref(),
        Some("Amazon AWS")
    );
    assert_eq!(
        hosting_network(Some(24940), Some("Hetzner Online GmbH")).as_deref(),
        Some("Hetzner")
    );
    assert_eq!(
        hosting_network(Some(1), Some("Example Hosting Ltd")).as_deref(),
        Some("Example Hosting Ltd")
    );
    // Consumer ISPs, mobile carriers and privacy relays stay human.
    assert_eq!(
        hosting_network(Some(7922), Some("Comcast Cable Communications")),
        None
    );
    assert_eq!(hosting_network(Some(21928), Some("T-Mobile USA")), None);
    assert_eq!(hosting_network(Some(13335), Some("Cloudflare, Inc.")), None);
    assert_eq!(
        hosting_network(Some(36183), Some("Akamai Technologies, Inc.")),
        None
    );
    assert_eq!(hosting_network(Some(714), Some("Apple Inc.")), None);
    assert_eq!(hosting_network(None, None), None);
}

mod ai_visibility {
    use slimlytics_backend::traffic::{
        ai_crawler_role, automation_metadata, crawl_referral_gap, referral_source, CrawlPurpose,
        SourceKind,
    };

    #[test]
    fn separates_search_training_and_agent_crawlers_per_platform() {
        let cases = [
            ("OAI-SearchBot", "ChatGPT", CrawlPurpose::Search),
            ("GPTBot", "ChatGPT", CrawlPurpose::Training),
            ("ChatGPT-User", "ChatGPT", CrawlPurpose::Agent),
            ("Claude-SearchBot", "Claude", CrawlPurpose::Search),
            ("ClaudeBot", "Claude", CrawlPurpose::Training),
            ("Claude-User", "Claude", CrawlPurpose::Agent),
            ("PerplexityBot", "Perplexity", CrawlPurpose::Search),
            ("Perplexity-User", "Perplexity", CrawlPurpose::Agent),
            ("Google-Extended", "Gemini", CrawlPurpose::Training),
            ("GrokBot", "Grok", CrawlPurpose::Search),
        ];
        for (name, platform, purpose) in cases {
            let role = ai_crawler_role(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((role.platform, role.purpose), (platform, purpose), "{name}");
        }
        // AI crawlers with no attributable assistant stay unknown rather than guessed.
        assert!(ai_crawler_role("CCBot").is_none());
        assert!(ai_crawler_role("Bytespider").is_none());
        assert!(ai_crawler_role("").is_none());
    }

    #[test]
    fn recognises_new_assistant_user_agents() {
        let m = automation_metadata("Mozilla/5.0 (compatible; Claude-SearchBot/1.0)").unwrap();
        assert_eq!((m.name, m.category), ("Claude-SearchBot", "ai-crawler"));
        let m = automation_metadata("Mozilla/5.0 (compatible; GrokBot/1.0)").unwrap();
        assert_eq!((m.name, m.category), ("GrokBot", "ai-crawler"));
    }

    #[test]
    fn classifies_human_referrals_by_platform() {
        let src = |h: Option<&str>, s: Option<&str>| {
            let r = referral_source(h, s);
            (r.kind, r.name)
        };
        assert_eq!(src(Some("chatgpt.com"), None), (SourceKind::Ai, "ChatGPT"));
        assert_eq!(
            src(Some("CHAT.OPENAI.COM."), None),
            (SourceKind::Ai, "ChatGPT")
        );
        assert_eq!(src(None, Some("chatgpt.com")), (SourceKind::Ai, "ChatGPT"));
        assert_eq!(src(Some("claude.ai"), None), (SourceKind::Ai, "Claude"));
        assert_eq!(
            src(Some("www.perplexity.ai"), None),
            (SourceKind::Ai, "Perplexity")
        );
        assert_eq!(
            src(Some("gemini.google.com"), None),
            (SourceKind::Ai, "Gemini")
        );
        assert_eq!(
            src(Some("copilot.microsoft.com"), None),
            (SourceKind::Ai, "Copilot")
        );
        assert_eq!(src(Some("grok.com"), None), (SourceKind::Ai, "Grok"));
        assert_eq!(
            src(Some("chat.deepseek.com"), None),
            (SourceKind::Ai, "Other AI")
        );
        assert_eq!(
            src(Some("www.google.co.uk"), None),
            (SourceKind::Search, "Google")
        );
        assert_eq!(
            src(Some("www.bing.com"), None),
            (SourceKind::Search, "Bing")
        );
        assert_eq!(
            src(Some("duckduckgo.com"), None),
            (SourceKind::Search, "DuckDuckGo")
        );
        assert_eq!(src(None, Some("google")), (SourceKind::Search, "Google"));
        assert_eq!(src(None, None), (SourceKind::Direct, "Direct"));
        assert_eq!(
            src(Some("news.example"), None),
            (SourceKind::Other, "Other")
        );
        // Lookalike hosts are not assistants or search engines.
        assert_eq!(
            src(Some("notchatgpt.com"), None),
            (SourceKind::Other, "Other")
        );
        assert_eq!(
            src(Some("google.evil.example"), None),
            (SourceKind::Other, "Other")
        );
    }

    #[test]
    fn flags_frequent_crawls_with_few_referrals() {
        assert!(crawl_referral_gap(500, 0));
        assert!(crawl_referral_gap(100, 1));
        assert!(!crawl_referral_gap(50, 1));
        assert!(!crawl_referral_gap(100, 5));
        // Too few crawls to say anything.
        assert!(!crawl_referral_gap(10, 0));
    }
}
