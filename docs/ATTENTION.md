# Needs attention: what to look at across all sites

The **All sites** dashboard opens with a **Needs attention** panel. It checks every site you are
a member of and lists the problems and opportunities worth your time, ranked.

## What it looks for

| Finding | Signal | Link opens |
| --- | --- | --- |
| Tracking outage | The site's tracking-health cadence is `outage` (high) or `delayed` (medium): it has been silent far longer than its own recent traffic predicts. The same check as the site's Settings health panel. | Settings |
| Unusual traffic | Visitors in the period vs the period before rose or fell sharply. | Overview |
| New referral | A referring site sent visitors this period and none in the previous period. | Referrers |
| Declining organic page | A landing page's Organic Search visitors fell sharply. | Pages |
| Device conversion drop | A device type's share of sessions that complete any goal fell sharply. | Devices |
| AI referral change | Visitors from AI assistants (ChatGPT, Perplexity, Claude, Gemini, Copilot and others) rose or fell sharply. | Referrers |

Visitor comparisons use human page views. Outages use collection health. Periods are
the last 7, 14 or 28 complete site-local calendar days compared with the same length just before.
Links pin inclusive dates and `traffic=human` without changing your saved traffic preference. Outages are live.

Each finding shows the site, the evidence (before → after), a recommendation and a link to
the site's relevant panel for the same number of days. When the finding is about one page,
referrer, device or channel, the link carries `?focus=dimension:value` and the panel shows a
"From Needs attention" note with a clear-filter link. Reports filter before limiting rows;
page focus also restricts results to Organic Search. Reports use site-local calendar days.

## Avoiding noise

A change is only reported when it is large **and** unlikely to be chance:

- Site traffic: at least 50 visitors in the busier period; segments (a page, AI assistants): 20.
- At least a 40% change, and at least 3 standard deviations (Poisson) apart.
- New referrals: at least 10 visitors and none in the previous period.
- Conversion rates: at least 50 sessions in both periods, 5 earlier conversions, a 40% relative
  drop and a two-proportion z-score beyond 2.5.
- At most three findings of one kind per site, selected using the requested sort order.

Thresholds live in `backend/src/attention.rs` (`DEFAULT_THRESHOLDS`).

## Sorting and states

- **Priority** (default): severity first (outages and steep drops are high), then how unlikely
  the change is to be chance.
- **Opportunity**: visitors (or conversions, or expected events for an outage) at stake.
- **All quiet**: every site was checked and nothing crossed the thresholds.
- **Partial data**: listed separately. `shortHistory` sites (created, or retained, for less
  than two periods) are only checked for outages; `unavailable` sites failed to load; at most
  200 sites are checked per request (`notChecked` for the rest). One site failing never hides
  the others' findings.

The panel follows the portfolio **Show** filter (pins and groups) so it describes the same
sites as the cards. While open, it checks again five minutes after each request finishes,
so outages, recoveries and completed days update without reloading the dashboard.

## API

`GET /api/portfolio/attention?days=7|14|28&sort=priority|opportunity` (defaults 7, priority).
Requires a signed-in user or an API token with `analytics:read`; only sites the caller is a member
of are examined. Unknown parameters or values return `400`.

```json
{
  "days": 7, "sort": "priority", "sitesChecked": 4,
  "checkedAt": "…",
  "findings": [{
    "siteId": "…", "siteName": "Shop", "kind": "organicDecline", "severity": "high",
    "score": 307.5, "opportunity": 35, "title": "Organic visitors to /guide fell -88%",
    "evidence": {"path": "/guide", "current": 5, "previous": 40, "change": -87.5},
    "recommendation": "…",
    "link": {"view": "pages", "days": 7, "from": "2026-03-04", "to": "2026-03-10", "filter": {"dimension": "page", "value": "/guide"}}
  }],
  "partial": [{"siteId": "…", "siteName": "New site", "reason": "shortHistory"}]
}
```

## Privacy

Findings are computed from aggregate counts already shown on each site's dashboard. No
visitor identifiers, IP-derived data or form values are returned. Referrer hosts and page paths
are the already-redacted values stored at collection.

## Tests

```sh
cargo test --manifest-path backend/Cargo.toml --lib attention
# Disposable database only
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test attention -- --ignored
cd frontend && npx vitest run tests/attention.test.ts
```
