# Agent integration

Slimlytics exposes the same deterministic analytics semantics through REST and MCP. For browser OAuth login and automatic website installation, start with [MCP.md](MCP.md). Agents can also use scoped personal API tokens.

## Agent keys: read-only and site-limited by default

Create agent keys under **Account → Agent keys**, or with `POST /api/account/tokens` from a signed-in session. A new key:

- is **read-only** (`sites:read`, `analytics:read`) unless you tick or list write scopes;
- reaches **only the sites you choose** (`"siteIds": [...]`, each one you can access). Account-wide access needs the explicit opt-in `"allSites": true`, which also covers sites added later. A request with neither is refused with `400`, as is one with both;
- can be **revoked** at any time, effective on the next request;
- leaves a **redacted activity history** (`GET /api/account/tokens/{tokenId}/activity`, or **Activity** in the account page).

```bash
curl -X POST "$SLIMLYTICS_URL/api/account/tokens" \
  -H "Authorization: Bearer $SESSION_JWT" -H 'Content-Type: application/json' \
  -d '{"name":"weekly report agent","expiresInDays":90,"siteIds":["<site-uuid>"]}'
```

A site-limited key:

- sees only its sites in `GET /api/sites` and the MCP `list_sites` tool;
- gets `404` for any other site's routes, the same answer as a site that does not exist;
- gets `403` for cross-site and account routes: `/api/sites/summary`, `/api/portfolio*`, `POST /api/sites`, `/api/sites/ensure`, alert destinations, briefings and other account settings. It can still call `GET /api/auth/me` and revoke itself (`DELETE /api/account/tokens/current`);
- cannot use MCP `setup_site`. Site-specific tools refuse other sites' `siteId`s. Portfolio tools (`portfolio_overview`, `portfolio_attention`, …) are limited to the key's sites when `siteIds` is omitted and refuse a list that names any other site.

Site membership is still checked on every call, so a key loses a site as soon as its owner does. Write scopes still need an owner or admin role where they did before.

**Backwards compatibility:** keys created before site selection existed, and MCP OAuth connections, have `siteIds: null` and `allSites: true`. They keep exactly the access they had. Clients that create keys must now send `siteIds` or `allSites`; the bundled CLI sends `allSites: true` for its own sign-in key. Older CLI builds cannot sign in until they are upgraded. The live stream (`/api/sites/{siteId}/stream?token=`) now also requires `analytics:read` for API keys, matching the scope map.

### Activity history

REST authorization checks through the shared caller and stream handlers record `allowed` or `denied` (not the final HTTP status). MCP tool calls record `success`, `error` or `denied`. Each record has its time, its action, its site (when the caller is a member) and its outcome. REST actions are the method and path with IDs replaced by `{id}`. Query strings are never recorded. The activity endpoint returns the 200 newest records. For MCP calls it shows argument **names** only (`argumentKeys`), never their values. Revoked keys keep their history. Only a signed-in session can read activity or mint keys. Site-limited keys cannot list or revoke other keys; account-wide keys retain the CLI’s existing list and revoke operations with `sites:read` and `sites:write`, respectively. Audit writes are best effort. Deploy the migration and updated backend before enabling the new UI; do not serve restricted keys through an older backend, which cannot enforce site selection.

### Permission audit (#151)

Before this change every personal key reached every site its owner could, and the REST layer audited nothing. MCP tool calls were audited with full inputs. Scopes were already least-privilege: the default was `sites:read analytics:read`, and writes were opt-in. Site keys (`serverWriteKey`, `proxyKey`) were already withheld from keys without `sites:write`. Admin routes and key minting already refused API keys. Site selection, REST auditing and the activity view close the remaining gaps.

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

Every analytics call requires an explicit site ID and inclusive `from`/`to` dates. Results include a generation time, source evidence, definitions where metrics can be ambiguous, and a freshness field such as `dataThrough`. `list_sites` returns each site's `retentionDays` and `trackingStartedAt` (its earliest retained event; null without `analytics:read`). `analytics_summary`, `dimension_report` and `search_console_report` accept `filters` (for example `[{"dimension":"page","op":"starts_with","value":"/blog/"}]`; operators `eq`, `neq`, `contains`, `not_contains`, `starts_with`, `not_starts_with`, `in`, `not_in`), and the two reports accept a `secondaryDimension` (for example page by source, or query by page). `dimension_report` also takes the time dimensions `date`, `week`, `month` and `hour`, bucketed in the site's timezone and, as the primary dimension, returned in time order (every day of the range for `date` without a `secondaryDimension`; hours carry their UTC offset), so one call returns a daily series of page views, visitors and sessions. Referrals from the site's own domain, its subdomains and its configured internal domains (`PUT /api/sites/{siteId}/internal-domains`, also listed by `list_sites` as `internalDomains`) are grouped as `(internal)` in `referrer` and `source` rows. `hostname` reports the page's host. To keep app or admin pages out of the data altogether, set path patterns with `PUT /api/sites/{siteId}/excluded-paths` (for example `/admin-*` and `/app/*`; `list_sites` returns them as `excludedPaths`): matching browser and server events are acknowledged but never stored. To scope reports to part of a site instead, filter `page` with `starts_with`. `analytics_summary` and `dimension_report` take `traffic`: `human` (default), `suspected` (people plus likely automated traffic) or `all` (also declared crawlers). `analytics_summary` always returns `trafficBreakdown` (human, likely automated by reason, and declared bots for the same filters), and the `traffic_class` and `automation` dimensions split rows the same way. With an ASN database (`make geoip... [truncated]

Tool calls are recorded in `agent_audit_log` with the account, token, site, UUID request ID, recognized argument names, action, outcome, and timestamp. REST calls made with a key are recorded there too, without inputs. Secrets and raw visitor addresses are not included. The account owner sees a redacted view (argument names only); see [Activity history](#activity-history).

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
