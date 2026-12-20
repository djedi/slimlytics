# Agent integration

Slimlytics exposes the same deterministic analytics semantics through REST and MCP. For browser OAuth login and automatic website installation, start with [MCP.md](MCP.md). Agents can also use scoped personal API tokens.

## Token scopes

Create a token with only the scopes the workflow needs:

- `sites:read`: list and inspect site configuration
- `sites:write`: create or change sites
- `analytics:read`: overview, reports, visitors, journeys, funnels, and MCP analytics tools
- `analytics:write`: goals, annotations, and funnels
- `integrations:read`: connected-service reports through MCP
- `integrations:write`: connect, sync, or disconnect external services

Tokens are shown once, expire, can be revoked, and are never accepted as collection write keys.

## MCP

The Streamable HTTP endpoint is:

```text
POST https://slimlytics.com/api/mcp
Authorization: Bearer slyt_...
Content-Type: application/json
```

Slimlytics implements JSON-RPC 2.0 lifecycle and tools for the MCP `2025-03-26`, `2025-06-18`, and `2025-11-25` revisions. It is stateless and does not open a server-to-client SSE stream. The available tools are:

- `setup_site` — create or reuse a site and return first-party installation artifacts
- `tracking_setup` — retrieve an existing site installation
- `list_sites`
- `analytics_summary`
- `dimension_report`
- `search_console_report` — cached Google Search Console rows, with a `status` (`not_configured`, `not_connected`, `no_property`, `sync_pending`, `error` or `ok`) and `statusMessage` that explain an empty result
- `bing_webmaster_report` — cached Bing Webmaster Tools rows, with the same `status` fields
- `marketing_brief`
- `list_goals` — goals with all-time conversions
- `create_goal` — create or reuse a conversion goal (`analytics:write`) and get the event instrumentation for the website
- `delete_goal` — delete a goal (`analytics:write`)
- `conversions_report` — conversions per goal for explicit dates, with daily rows, first-touch sources, channels and landing pages, and the most recent conversions

Every analytics call requires an explicit site ID and inclusive `from`/`to` dates. Results include a generation time, source evidence, definitions where metrics can be ambiguous, and a freshness field such as `dataThrough`. `list_sites` returns each site's `retentionDays` and `trackingStartedAt` (its earliest retained event; null without `analytics:read`). `analytics_summary`, `dimension_report` and `search_console_report` accept `filters` (for example `[{"dimension":"page","op":"starts_with","value":"/blog/"}]`; operators `eq`, `neq`, `contains`, `not_contains`, `starts_with`, `not_starts_with`, `in`, `not_in`), and the two reports accept a `secondaryDimension` (for example page by source, or query by page). `dimension_report` also takes the time dimensions `date`, `week`, `month` and `hour`, bucketed in the site's timezone and, as the primary dimension, returned in time order (every day of the range for `date` without a `secondaryDimension`; hours carry their UTC offset), so one call returns a daily series of page views, visitors and sessions. Referrals from the site's own domain, its subdomains and its configured internal domains (`PUT /api/sites/{siteId}/internal-domains`, also listed by `list_sites` as `internalDomains`) are grouped as `(internal)` in `referrer` and `source` rows. `hostname` reports the page's host. To keep app or admin pages out of the data altogether, set path patterns with `PUT /api/sites/{siteId}/excluded-paths` (for example `/admin-*` and `/app/*`; `list_sites` returns them as `excludedPaths`): matching browser and server events are acknowledged but never stored. To scope reports to part of a site instead, filter `page` with `starts_with`. `analytics_summary` and `dimension_report` take `traffic`: `human` (default), `suspected` (people plus likely automated traffic) or `all` (also declared crawlers). `analytics_summary` always returns `trafficBreakdown` (human, likely automated by reason, and declared bots for the same filters), and the `traffic_class` and `automation` dimensions split rows the same way. With an ASN database (`make geoip` downloads DB-IP ASN Lite; set `GEOIP_ASN_DATABASE_PATH`), browser traffic from cloud and hosting networks is classed as likely automated (`datacenter`); content-delivery and privacy-relay networks such as iCloud Private Relay are not. `channel` groups each page view as Internal, AI Assistants, Paid Search, Paid Social, Paid Other, Email, Organic Search, Organic Social, Direct, Other Campaign or Referral; `entry_channel` is the channel of a session's first page view in the requested dates; `source_name` names known platforms (Google for both `www.google.com` and `utm_source=google`). `event_name` and `event_property` (with `propertyKey`, such as `cluster`) break custom events down by name or property value; those rows count `events` rather than page views, and combine with `page`, `entry_page` or `entry_channel` to show where events happen and where their visitors came from. `entry_page` and `exit_page` are the first and last page of each session in the range and `entry_source` its landing source (pair `entry_page` with `entry_source` to see where landings came from); with them, rows also carry `bounceRate`, and as filters they select whole sessions (for example everything visitors did after landing on `/pricing/`). `analytics_summary` and `dimension_report` return `coverage` (`trackingStartedAt`, `requestedFrom`, `effectiveFrom` and a `note` when the range starts before tracking began), and `analytics_summary` returns `comparison` with the previous period's dates, whether it has data, and why change percentages are null when it does not. A single metric's `change_percent` is also null when its own previous value is zero.

Tool calls are recorded in `agent_audit_log` with the account, token, site, request ID, inputs, action, outcome, and timestamp. Secrets and raw visitor addresses are not included.

`marketing_brief` returns the same completed-day payload used by scheduled webhooks, including comparisons, top pages, anomaly evidence, crawler traffic, revenue, generation time, and `dataThrough`.

## Scheduled delivery

Use `/api/sites/{siteId}/report-subscriptions` to create daily or weekly HTTPS webhook delivery. The creation response includes a signing secret once. Verify the URL-safe HMAC-SHA256 value in `X-Slimlytics-Signature` against the exact request body before processing it.

Webhook destinations are DNS-resolved immediately before delivery, pinned for the request, restricted to public addresses on HTTPS port 443, and cannot redirect. Delivery attempts and errors are retained for inspection. An anomaly-only subscription records a skipped delivery when no material anomaly is present.

## Server collection

Site responses include a separate `serverWriteKey` for owners and admins (API tokens need `sites:write`); others see `serverWriteKeyHint`, and `POST /api/sites/{siteId}/keys` returns it to owners and admins. Use it only with the batched server request endpoint documented in [SERVER_INGESTION.md](SERVER_INGESTION.md). Supply a stable per-request `idempotencyKey`; raw client IPs are transformed and discarded rather than persisted.

## Reliable writes

Send an `Idempotency-Key` header when an agent creates annotations or funnels:

```text
Idempotency-Key: campaign-agent:550e8400-e29b-41d4-a716-446655440000
```

Keys must be 8-128 URL-safe characters. Slimlytics serializes concurrent requests with the same account, site, operation, and key, then returns the original status and body for retries for 24 hours.

## Interpretation rules

- Treat site-local inclusive dates as the reporting boundary.
- Surface `dataThrough` when reporting conclusions.
- Do not compare Search Console and browser sessions as if they were the same metric.
- Search Console may return top rows rather than every row.
- Bing Webmaster query and page rows come in roughly weekly buckets; use ranges of a week or more, and do not add Bing and Google clicks for the same query as if they were deduplicated.
- Human reports exclude known bots and internal traffic.
- AI referral reports measure people arriving from AI products. AI crawler reports measure identified automation and require server-side collection for crawlers that do not execute JavaScript.
