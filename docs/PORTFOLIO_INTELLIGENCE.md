# Portfolio intelligence over MCP, API and CLI

Nine read-only questions about every site you can see. Each one has the same answer over:

- **MCP**: `tools/call` with the tool name (for example `traffic_changes`).
- **API**: `GET /api/portfolio/intelligence/{tool}`.
- **CLI**: `slimlytics portfolio <tool-with-dashes>` (for example `traffic-changes`).

None of them measure anything new. Each one reuses a report you already have, so the numbers
match the dashboard.

| Tool | What it answers | Built from |
| --- | --- | --- |
| `portfolio_overview` | Visitors and page views per site vs the previous period, plus each site's firing alerts | Distinct visitors across all human events; only pageview events count as views |
| `portfolio_attention` | Ranked problems and opportunities | [Needs attention](ATTENTION.md) |
| `seo_opportunities` | Quick wins and rising queries, by estimated clicks per covered day (`potential`): quick-win totals divided by covered days, rising impression gains per day times observed CTR, or current clicks per covered day for newly reported queries | [SEO opportunities](SEO_OPPORTUNITIES.md) (Search Console, Bing) |
| `content_decay` | Pages losing traffic, by traffic lost per day | Attention `organicDecline`, plus SEO decaying and inactive pages |
| `traffic_changes` | Big site-wide traffic changes, new referrers, AI referral changes | Attention |
| `conversion_opportunities` | Device conversion-rate drops; goals that fell 40% or more (from at least 5 completions) or stopped | Attention, goal completions |
| `tracking_health` | Live collection health, outages and delays first | [Tracking health](TRACKING_HEALTH.md) |
| `ai_visibility` | AI assistant referrals vs the previous period and vs search, top assistants | [AI visibility](AI_VISIBILITY.md) |
| `weekly_briefing` | Last complete week per site, plus the headline action | [Briefings](BRIEFINGS.md) |

## Parameters

| Name | Values | Default |
| --- | --- | --- |
| `days` | 7, 14 or 28 complete days in each site's timezone, compared with the same length before. `weekly_briefing` always uses the latest seven days complete across the selected sites and briefing timezone, and `tracking_health` is live. | 7 |
| `limit` | 1–50 items | 10 |
| `siteIds` | MCP: an array of site IDs. API: comma-separated. CLI: repeat `--site`. At most 200. | every site you can see |

Unknown parameters and out-of-range values return `400` over the API and an error result over
MCP. The CLI rejects them before sending a request.

## Response

```json
{
  "tool": "traffic_changes",
  "schemaVersion": 1,
  "generatedAt": "2026-12-22T09:00:00Z",
  "period": {"days": 7, "description": "The last 7 complete days in each site's timezone, compared with the 7 days before."},
  "coverage": {
    "sitesInScope": 3, "sitesChecked": 3,
    "partial": [{"siteId": "…", "siteName": "New site", "reason": "shortHistory"}]
  },
  "alerts": {
    "firing": 1, "unread": 2,
    "items": [{"siteId": "…", "siteName": "Shop", "kind": "trafficDrop", "subject": "Visitors", "value": -80, "since": "…"}]
  },
  "items": [{
    "siteId": "…", "siteName": "Shop", "kind": "unusualTraffic", "severity": "high",
    "title": "Visitors fell -80%", "evidence": {"current": 40, "previous": 200, "change": -80},
    "recommendation": "…",
    "links": {
      "dashboard": "https://analytics.example.com/app/…/overview?from=2026-12-15&to=2026-12-21",
      "api": "/api/portfolio/attention?days=7"
    }
  }],
  "totalItems": 1,
  "truncated": false
}
```

- **items** are already ranked. Only `limit` are returned; `totalItems` and `truncated` say how
  many there were.
- **links.dashboard** opens the dashboard panel the evidence comes from, for the same dates
  (with `focus=` when the item is about one page, referrer or device). **links.api** is the API
  report with the full detail.
- **coverage.partial** lists up to 50 reasons (`partialCount`, `partialTruncated`), including
  `insufficientSearchData` for unevaluated search checks and `shortHistory` (retained history
  does not cover the comparison period), `notConnected` (no Search
  Console or Bing connection, for the SEO tools), `unavailable` (the site's data could not be
  read; other sites are still answered) and `notChecked` (more than 50 sites per request for
  per-site tools, more than 200 for attention, or beyond the briefing's site limit).
- **alerts** summarizes your own enabled alert rules that are firing, and your unread alert
  notifications, for the sites in scope (at most 10 listed).
- `ai_visibility` adds `limits` (what referrals and crawls can and cannot prove);
  `weekly_briefing` adds `topAction` and the briefing's `period.from`, `period.to` and timezone.

## Permissions and privacy

- API tokens and MCP grants need `analytics:read`, for all nine tools. Both return HTTP `403` without it.
- Only sites you are a member of are read. Naming a site you cannot see (or that does not exist)
  in `siteIds` fails the whole request as not found, without saying which site.
- Results are aggregates already shown on each site's dashboard: no visitor IDs, IP-derived data
  or form values. Paths and referrers are the redacted values stored at collection.
- MCP calls are recorded in the agent audit log like the other tools.

## Examples

```sh
curl -H "Authorization: Bearer $SLIMLYTICS_TOKEN" \
  "https://analytics.example.com/api/portfolio/intelligence/content_decay?days=28&limit=20"
slimlytics portfolio tracking-health
slimlytics --json portfolio ai-visibility --days 28 --site "$SITE_ID"
```

## Tests

```sh
cargo test --manifest-path backend/Cargo.toml --lib intelligence
cargo test --manifest-path cli/Cargo.toml --test portfolio_contract
# API/MCP contract (disposable database only)
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml \
  --test portfolio_intelligence -- --ignored
```
