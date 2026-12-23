# API overview

Interactive Scalar reference: `https://slimlytics.com/api/docs`

OpenAPI 3.1 JSON: `https://slimlytics.com/api/openapi.json`

The OpenAPI document is the machine-readable public contract and covers every authentication, account-token, site/settings, collection, reporting, goal, export, real-time, and first-party tracker route.

Account, token, site, goal, and collection request/response objects use camelCase fields. Reporting schemas retain their documented wire names where the backend returns fields such as `change_percent` or `occurred_at`. Authenticated requests send an `Authorization: Bearer <token>` header. Error responses use a stable machine-readable code and a human-readable message.

## System

- `GET /health` — process liveness
- `GET /ready` — PostgreSQL readiness

## Authentication

- `POST /api/auth/register`
- `POST /api/auth/login`
- `POST /api/auth/refresh` — exchange a refresh token for a new access token and a rotated refresh token
- `POST /api/auth/logout` — end the session named by the Bearer token and/or `{ "refreshToken": "..." }` (works after the access token expires)
- `POST /api/auth/passkey/start`, `POST /api/auth/passkey/finish` — usernameless passkey sign-in
- `POST /api/auth/mfa/start`, `POST /api/auth/mfa/finish` — verify a passkey from an existing session
- `GET /api/auth/me` — includes `isAdmin`, `passkeyCount`, and `mfaVerified`

Passwords are hashed with Argon2. Sign-in returns `{ token, refreshToken, expiresIn }`. The access token is a short-lived JWT signed with `JWT_SECRET` (`ACCESS_TOKEN_TTL_SECONDS`, one hour by default) and bound to a server-side session, so signing out, revoking a device, or disabling the account ends it immediately. Access tokens without a session (issued before sessions existed) are refused. The `slrt_...` refresh token is stored only as a SHA-256 digest and is single use: each refresh returns a new one. A session stays signed in for 30 days after its last refresh and at most 365 days. Every rotated-out refresh token is remembered for the session's lifetime; replaying any of them more than a minute after it was used is treated as theft and ends the session.

Passkeys use WebAuthn with the server's `SLIMLYTICS_BASE_URL` as the relying party, so they only work when the dashboard is opened at that origin. Signing in with a passkey, or verifying one from a password session, marks the session as MFA-verified for 12 hours.

## Account security

- `GET /api/account/sessions`, `DELETE /api/account/sessions/{sessionId}` — signed-in devices
- `GET /api/account/passkeys`, `DELETE /api/account/passkeys/{passkeyId}`
- `POST /api/account/passkeys/register/start`, `POST /api/account/passkeys/register/finish`

These accept browser sessions only. The first passkey requires `currentPassword`. Once any passkey exists, adding or removing one requires an MFA-verified session, so a stolen password alone can never replace someone's passkeys. Passkeys are created as discoverable credentials so they work for usernameless sign-in. Someone who loses every passkey signs in with their password and an operator runs `scripts/passkey-reset.sh EMAIL` after confirming their identity.

## Admin

- `GET /api/admin/overview`, `GET /api/admin/users?q=&limit=&offset=`, `GET /api/admin/users/{userId}`
- `POST /api/admin/users/{userId}/disable`, `/enable`, `/revoke-sessions`
- `DELETE /api/admin/users/{userId}` with `{ "confirmEmail": "..." }`
- `GET /api/admin/audit`

Admin routes need an admin account **and** a session that verified a passkey within 12 hours; otherwise they return `403` with error code `mfa_required`. API tokens are always refused. Admin status is granted only out of band with `scripts/admin-grant.sh EMAIL` (or `--revoke`), never through the API. Admins cannot change their own account or other admins from the portal. Disabling an account revokes its sessions, API tokens, MCP connections, and pending MCP authorization codes, and OAuth token exchange refuses disabled accounts. Deleting one also deletes sites it alone owns and is refused while a Stripe subscription is active. Every action is written to the admin audit log.

## Account API tokens

- `POST /api/account/tokens` — create a personal API token using a session JWT
- `GET /api/account/tokens` — list active token metadata
- `DELETE /api/account/tokens/{tokenId}` — immediately revoke a token
- `DELETE /api/account/tokens/current` — revoke the personal token authenticating this request
- `GET /api/account/tokens/{tokenId}/activity` — the key's 200 most recent calls, redacted (session JWT only; works for revoked keys)

Creation accepts `{ "name": "reporting agent", "expiresInDays": 365, "siteIds": ["…"] }` or, for account-wide access, `"allSites": true` instead of `siteIds`. One of the two is required. Scopes default to read-only `["sites:read","analytics:read"]`. List and create responses include `siteIds` (`null` for account-wide keys) and `allSites`. Site-limited keys get `404` for other sites and `403` for cross-site routes; see [AGENT_INTEGRATION.md](AGENT_INTEGRATION.md#agent-keys-read-only-and-site-limited-by-default). The response contains the `slyt_...` secret exactly once. Slimlytics stores only a SHA-256 digest of the 256-bit random secret, and list responses expose only a short prefix and timestamps. Tokens expire after 365 days by default; accepted bounds are 1–3650 days. A personal token can use account and site APIs but cannot mint another token—creating one requires a password-authenticated session JWT.

API tokens and JWTs use the same Bearer header. Revoked or expired tokens return `401`. See `CLI.md` for the supported client and agent workflow.

## Sites

- `GET /api/sites`
- `POST /api/sites`
- `POST /api/sites/ensure` — atomically create or reuse a canonical domain
- `GET /api/sites/{siteId}`
- `PUT /api/sites/{siteId}`
- `PUT /api/sites/{siteId}/anti-adblock`
- `POST /api/sites/{siteId}/keys` — the site's `writeKey`, `serverWriteKey`, and `proxyKey` (owners and admins; API tokens need `sites:write`)
- `DELETE /api/sites/{siteId}`

A site has a display name, canonical URL, timezone, allowed origins, retention policy, status, independently rotatable collection write key, and a persisted anti-adblock server type, JavaScript path, and beacon path. New sites receive random neutral path defaults. Domains are canonicalized case-insensitively and globally unique; an account cannot claim a domain already managed by another account. `ensure` returns `{ "created": boolean, "site": {...} }` and is safe for retrying agents. The anti-adblock update body is `{ "serverType": "caddy|nginx|apache", "jsPath": "/...js", "beaconPath": "/..." }`.

`GET /api/sites` and `GET /api/sites/{siteId}` include the secret `serverWriteKey` and `proxyKey` only when the caller is an owner or admin of that site and, for API tokens, the token has `sites:write`. Every response includes `serverWriteKeyHint` and `proxyKeyHint` (the last four characters) and `canManageKeys` (whether the keys were included). Viewers and read-only tokens still get the public browser `writeKey`. Owners and admins can always fetch the keys with `POST /api/sites/{siteId}/keys`. Create and update responses still return the full site to the owners and admins who make them. `ensure` follows the read rule: when it reuses a site the caller only views, the site comes back with the hints and without the secret keys.

## Read-only share links

Owners and admins publish revocable public stats pages, client links and embedded charts. Each link has chosen aggregate metrics, a fixed trailing range, and an optional password and expiry. See [SHARING.md](SHARING.md).

- `GET|POST /api/sites/{siteId}/shares`, `PATCH /api/sites/{siteId}/shares/{shareId}`, `POST /api/sites/{siteId}/shares/{shareId}/revoke`
- `GET /api/shared/{token}/badge.svg`: anonymous milestone badge for `kind: "badge"` links; `no-cache` + `ETag`, `404` once revoked ([BADGES.md](BADGES.md))
- `GET /api/shared/{token}` and `POST /api/shared/{token}/unlock`: anonymous, aggregates only, `Cache-Control: no-store`

## Portfolio: pinned sites and groups

Each user organizes the All sites view for themselves; pins and groups are never visible to other members of a site. See [PORTFOLIO.md](PORTFOLIO.md) for dashboard usage.

- `GET /api/portfolio` — `{ "favorites": ["siteId"], "groups": [{ "id", "name", "siteIds": [], "brand": { "displayName", "template" } | null }] }`
- `PUT /api/sites/{siteId}/favorite` / `DELETE /api/sites/{siteId}/favorite` — pin or unpin (`204`, idempotent; any role, including viewers)
- `POST /api/portfolios` — `{ "name": "Clients", "siteIds": [] }` → `201` with the group
- `PATCH /api/portfolios/{groupId}` — `{ "name"?, "siteIds"? }`; `siteIds` replaces the membership
- `DELETE /api/portfolios/{groupId}` → `204`; the sites themselves are untouched
- `GET|PUT|DELETE /api/portfolios/{groupId}/brand`, `PUT|DELETE /api/portfolios/{groupId}/brand/logo` — white-label branding; share links take its `portfolioId`. See [WHITE_LABEL.md](WHITE_LABEL.md)
- `GET /api/portfolios/{groupId}/reports`, `PUT /api/portfolios/{groupId}/reports/{daily|weekly}`, `GET …/{daily|weekly}/preview` — branded email reports to your own address (session only)
- `GET /api/portfolio/attention?days=7|14|28&sort=priority|opportunity` — ranked findings (tracking outages, unusual traffic, new referrals, declining organic pages, device conversion drops, AI referral changes) across the caller's sites, each with evidence, a recommendation and a deep link, plus `partial` sites that could not be fully checked. See [ATTENTION.md](ATTENTION.md).
- `GET /api/portfolio/intelligence/{tool}?days=7|14|28&limit=1..50&siteIds=id,id` — compact, bounded answers for `portfolio_overview`, `portfolio_attention`, `seo_opportunities`, `content_decay`, `traffic_changes`, `conversion_opportunities`, `tracking_health`, `ai_visibility` and `weekly_briefing`, with coverage, evidence links and the caller's alert summary. The same tools are offered over MCP and `slimlytics portfolio`. Requires `analytics:read`. See [PORTFOLIO_INTELLIGENCE.md](PORTFOLIO_INTELLIGENCE.md).

Names are trimmed, 1–80 characters and unique per user ignoring case (`400` otherwise); a user may keep 100 groups. Pinning or grouping a site the caller is not a member of returns `404`, as does touching another user's group. When a membership is removed or a site deleted, it drops out of that user's pins and groups automatically; groups themselves remain, possibly empty. API tokens need `sites:read` to read and `sites:write` to change.

## Collection

- `POST /api/collect/{writeKey}`
- `GET /api/collect/{writeKey}` — non-ingesting proxy diagnostic
- `POST /api/e/{writeKey}` — neutral anti-adblock alias with identical behavior
- `GET /api/e/{writeKey}` — non-ingesting legacy-alias diagnostic

The browser tracker sends page views and custom events. The collector accepts `sendBeacon` bodies, applies origin checks, normalizes and redacts URLs, classifies bots (by product name and by published Google, Meta, and Bing crawler networks whose ad-review and preview fetchers send stock browser user agents) and internal traffic, and classifies as automated any browser event whose user agent names neither a browser nor an operating system or whose optional `webdriver` field is `true`, derives site-scoped anonymous identifiers, deduplicates event IDs, and persists accepted events.

Tracker 1.2.0 and later send `webdriver: true` only when the browser reports `navigator.webdriver`; older trackers omit it and keep ingesting. The flag is not kept as a field: the event is recorded as automated traffic with the reason `webdriver`, excluded from visitor reports, and never used to identify or profile a visitor. A background job also reclassifies as automated any browser visitor-day (anonymous identifiers rotate daily) that loads at least five pages, at least five and 60% of them distinct, with a median gap under two seconds, no custom events, and no referrer from another site. Heuristically reclassified events keep `trafficClass` `bot` with a stored reason (`webdriver`, `unparseable-ua`, or `rapid`) and are excluded from human reports, conversions, and displayed plan usage; they never appear in the AI-crawler report.

A write key authorizes ingestion only. It never grants dashboard or reporting access.

- `POST /api/ingest` — batched server events authorized by the `X-Slimlytics-Server-Key` header

Server ingestion accepts trusted access-log requests and server-confirmed custom events. Each event may carry `properties` with the same limits as browser events (a flat object, at most 16 KB serialized, numeric `revenue` and three-letter `currency` recorded as revenue) and `confirmed: true` on custom events to count them regardless of User-Agent bot classification. See [SERVER_INGESTION.md](SERVER_INGESTION.md).

## First-party tracker bootstrap

- `GET /p/{writeKey}/{beaconName}`

Returns the complete JavaScript tracker plus a site initializer targeting the exact same-origin `/{beaconName}` path. The bundle is embedded in the adapter-node build rather than loaded from the runtime working directory. Invalid keys or path names return `400`. See `FIRST_PARTY_PROXY.md` for the dashboard-generated server configurations.

## Reporting

- `GET /api/sites/summary?from=2026-07-01&to=2026-07-28` (overview cards for every site in one request; a single-day range adds `hourly`, each hour's visitors and page views in the site's timezone; `revenue` lists `{currency, current, previous}` per currency for the range and its comparison window — amounts in different currencies are never added together, and revenue sent without a currency has `currency: null`)
- `GET /api/sites/{siteId}/overview?from=2026-07-01&to=2026-07-28`
- `GET /api/sites/{siteId}/reports/pages`
- `GET /api/sites/{siteId}/reports/referrers`
- `GET /api/sites/{siteId}/reports/countries`
- `GET /api/sites/{siteId}/reports/devices`
- `GET /api/sites/{siteId}/reports/campaigns`
- `GET /api/sites/{siteId}/excluded-traffic?from=2026-07-01&to=2026-07-28`
- `GET /api/sites/{siteId}/ai-visibility?from=2026-07-01&to=2026-07-28` (AI assistant referrals vs. search/training/agent crawls vs. traditional search; see [AI_VISIBILITY.md](AI_VISIBILITY.md))
- `POST /api/conversions` with `X-Slimlytics-Server-Key` (idempotent server conversion/refund webhook), `GET|PUT /api/sites/{siteId}/revenue-attribution` (channel revenue report; opt-in toggle for editors); see [REVENUE_ATTRIBUTION.md](REVENUE_ATTRIBUTION.md)
- `GET|PUT|DELETE /api/sites/{siteId}/integrations/stripe` (opt-in Stripe adapter setup status, connect, disconnect) and `POST /api/integrations/stripe/{connectionId}/webhook` (Stripe-signed events); see [REVENUE_ATTRIBUTION.md](REVENUE_ATTRIBUTION.md#stripe-adapter)
- `GET|PUT|DELETE /api/sites/{siteId}/integrations/paddle` (opt-in Paddle Billing adapter setup status, connect with `secretKey`, disconnect) and `POST /api/integrations/paddle/{connectionId}/webhook` (`Paddle-Signature`-signed notifications); see [REVENUE_ATTRIBUTION.md](REVENUE_ATTRIBUTION.md#paddle-adapter)
- `GET|PUT|DELETE /api/sites/{siteId}/integrations/lemonsqueezy` (opt-in Lemon Squeezy adapter setup status, connect with `signingSecret`, disconnect) and `POST /api/integrations/lemonsqueezy/{connectionId}/webhook` (`X-Signature`-signed webhooks); see [REVENUE_ATTRIBUTION.md](REVENUE_ATTRIBUTION.md#lemon-squeezy-adapter)
- `GET|PUT|DELETE /api/sites/{siteId}/integrations/revenuecat` (opt-in RevenueCat adapter setup status, connect with `authorizationHeader`, disconnect) and `POST /api/integrations/revenuecat/{connectionId}/webhook` (`Authorization`-authenticated webhooks); see [REVENUE_ATTRIBUTION.md](REVENUE_ATTRIBUTION.md#revenuecat-adapter)
- `GET /api/sites/{siteId}/web-vitals?from=2026-07-01&to=2026-07-28[&device=mobile][&path=/pricing]` (p75 LCP, INP and CLS with samples and coverage, by device, page and day; p75 is null below 20 samples; see [WEB_VITALS.md](WEB_VITALS.md))
- `GET /api/sites/{siteId}/retention-cohorts?from=2026-07-01&to=2026-07-28` (share of each UTC day's visitors who came back later that day; retention across days is always `unavailable`; see [RETENTION_COHORTS.md](RETENTION_COHORTS.md))
- `GET /api/sites/{siteId}/heatmaps?from=2026-07-01&to=2026-07-28[&path=/pricing][&viewport=mobile]` (aggregate click and scroll bins of one enabled page; hidden below 20 sampled views and withheld below 5 per bin) and `PUT /api/sites/{siteId}/heatmap-pages` with `{"paths": ["/pricing"]}` (owners and admins; pages left out lose their data); see [HEATMAPS.md](HEATMAPS.md)
- `GET /api/sites/{siteId}/visitors`
- `GET /api/sites/{siteId}/events`

Overview, reports, visitors, events, and export accept inclusive `from` and `to` dates. Reports also accept a bounded `limit`. The overview and site summaries include a comparison period for percentage changes: by default the same number of days just before the range, or with `compare=week` the same days one week earlier. While the range is still in progress (for example today), the comparison is cut to the same elapsed time. A single-day overview also returns `hourly`, each local hour beside the same hour of the comparison day.

The overview, site summaries, and dimension reports accept `traffic=human|suspected|all`. `human` (the default) counts people only, exactly as when the parameter is omitted. `suspected` adds events that bot heuristics recorded as automated (`webdriver`, `unparseable-ua`, `rapid`, and `datacenter` for browsers on cloud or hosting networks when an ASN database is configured); `all` counts every event except internal traffic, including named crawlers. Non-default views read raw events rather than daily rollups, so they are slower on long ranges. Any other value is rejected with `400`. Goals, conversions, insights, visitors, export, briefs and plan usage always count people only; the MCP `analytics_summary` and `dimension_report` tools take the same `traffic` choice as an argument. `GET /api/sites/{siteId}/excluded-traffic?from=&to=` returns `{ "total": n, "byReason": [{ "reason": "rapid", "events": n }] }`: the events heuristics left out of the range.

## Goals

- `GET /api/sites/{siteId}/goals`
- `POST /api/sites/{siteId}/goals`
- `DELETE /api/sites/{siteId}/goals/{goalId}`
- `GET /api/sites/{siteId}/conversions`

A goal defines what counts as a conversion. It matches one event name exactly and an optional SQL-LIKE path pattern (`%` matches any characters). This covers custom-event goals, such as a `signup` event the website sends with `window.Slimlytics.event('signup')` or through server ingestion with `eventName`, and page goals (`pageview` with a pattern such as `/welcome%`), without collecting additional identity data. Creating a goal also counts retained events that already match it.

`GET /goals` returns all-time conversions and conversion rate, or, with both `from` and `to`, the figures for those inclusive site-local dates. `GET /conversions` takes `from`, `to`, an optional `goalId` and `limit` (0-500 recent conversions, default 50). It returns conversions, unique converters and conversion rate per goal against the preceding period, daily rows, top first-touch sources, and the most recent conversions with their page, source, country, device and event properties. `GET /events` accepts an optional `name` to return only events with that exact name. Goal reports count human traffic only.

## Export

- `GET /api/sites/{siteId}/export.csv`

The export uses the caller’s site authorization and report filters. Content-Disposition provides a safe filename.

## Real time

- `GET /api/sites/{siteId}/stream?token={accessToken}`

The response is `text/event-stream`. Native browser `EventSource` supplies the short-lived access token as a query parameter because it cannot set an Authorization header. Events include monotonically useful event IDs, typed JSON payloads, and heartbeat comments. Browsers may reconnect with `Last-Event-ID`; clients reconcile against durable overview/report endpoints after reconnection.

## Tracker API

The global tracker provides:

- `init(options)`
- `page(properties?)`
- `event(name, properties?)`
- `consent(granted)`
- `notFound()`
- `flush()`

Initialization options include the collector endpoint, site write key, batching interval, automatic SPA/page tracking, granular automatic events (`autoEvents`, `scrollThresholds`), DNT/GPC behavior, and initial consent state. See [Automatic events](AUTO_EVENTS.md) for the opt-ins, event names, properties and privacy rules. Sampled Core Web Vitals (`webVitals`, `data-web-vitals`) are described in [WEB_VITALS.md](WEB_VITALS.md), and aggregate heatmaps (`heatmap`, `data-heatmap-pages`) in [HEATMAPS.md](HEATMAPS.md).

### Ignore my visits

Open any page of the site with `#slimlytics-ignore` appended (for example `https://example.com/#slimlytics-ignore`) to stop counting that browser. The tracker stores `slimlytics_ignore=true` in that browser's `localStorage`, removes the fragment from the address bar, and sends nothing afterwards. Open `#slimlytics-ignore=off` to resume. The flag is only written when the site owner opens the link, so visitors are never affected, and fragments are never sent to the collector. The dashboard's site settings page has both links. `window.Slimlytics.isIgnored()` reports the current state.
