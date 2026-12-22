# AI visibility

**Insights → AI visibility** shows how AI assistants find your site and what the people they send you go on to do. The same data is available from `GET /api/sites/{siteId}/ai-visibility?from=YYYY-MM-DD&to=YYYY-MM-DD`. Any site member, viewers included, can read it. Anyone else gets `404`, a request without a token gets `401`, and a range longer than 367 days gets `400`.

## What it separates

For **ChatGPT, Claude, Perplexity, Gemini, Copilot and Grok** (plus an *Other AI* row for DeepSeek, You.com, Poe, Meta AI and Mistral), there are two kinds of activity:

| Signal | Source | Meaning |
| --- | --- | --- |
| Human referrals | Human sessions whose first page view came from the assistant's host (`chatgpt.com`, `claude.ai`, `perplexity.ai`, `gemini.google.com`, `copilot.microsoft.com`, `grok.com`, …) or carried its `utm_source` (ChatGPT adds `utm_source=chatgpt.com`) | A person clicked a link in an answer |
| Search crawls | `OAI-SearchBot`, `Claude-SearchBot`, `PerplexityBot`, `GrokBot` | Indexing for the assistant's answer search |
| Training crawls | `GPTBot`, `ClaudeBot`, `Google-Extended` | Collecting content for model training |
| Agent fetches | `ChatGPT-User`, `Claude-User`, `Perplexity-User` | Live fetches made for a user's request |

Crawlers are never counted as visitors. They are already classified as bots at collection time (`backend/src/traffic.rs`), and this report only counts them.

## What it compares

- **Sources:** AI assistants, traditional search (Google, Bing, DuckDuckGo, Yahoo, Yandex, Baidu, Ecosia, Brave, …), direct, and other referrals. Compare sessions, growth against the preceding equal period, pages per session, conversion rate (share of sessions completing at least one goal), and revenue. Conversion counts include repeat completions. Search includes tagged campaigns, not just organic visits.
- **Per assistant and per search engine:** the top landing pages by sessions, plus conversions and revenue. For search engines you also see Googlebot, Bingbot and similar crawl counts.
- **Crawled often, few visits:** an assistant is flagged when it made at least 50 crawls in the range but sent fewer than one human session per 50 crawls. Its most-crawled pages are listed so you can see what it reads without sending people back.

Each period uses the session's first human page view within that period. If a goal or revenue event occurs without a current page view, the session counts once in the current period using its landing from the preceding comparison period. Without a landing in either period, the outcome cannot be attributed. Only current-period outcomes are credited. Revenue uses the recorded currency. If several currencies appear, they are added without conversion and the report says so. The UI shows the leading page; the API returns up to five. Only recorded crawler page views count, so crawlers that never trigger collection are invisible.

## Unknowns and limits (also returned in `limits`)

- **Citations are inferred, not observed.** A crawl means a page was fetched, not that it was quoted. A referral only appears when someone clicks. Agent fetches are the closest signal to a citation, but they are still not proof.
- **Gemini and Copilot** ground their answers with Googlebot and Bingbot. That traffic can't be told apart from search crawling, so their AI crawl counts are incomplete. `Google-Extended` is mostly a robots.txt token.
- **Lost referrers:** assistant apps often strip the referrer. Those visits land as Direct. The report shows *direct sessions that landed on a deep page* as possible lost referrers but never counts them as AI.
- **Unattributed crawlers:** crawlers that serve several products, such as CCBot, Bytespider, Amazonbot and Meta, are listed by name and not assigned to any assistant.
- Crawlers that don't identify themselves can't be seen at all.

## Privacy

The report uses only fields Slimlytics already stores: the referrer host, `utm_source`, path, the session ID (a hashed, cookieless ID), goal completions and revenue. It adds no new collection, stores no IP addresses or query strings, and never reads form values.
