# Read-only dashboards, client links and embeds

Site owners and admins can publish a **revocable, read-only** view of a site's aggregate numbers.
This is Option A of the [public dashboard design note](PUBLIC_DASHBOARD.md), extended with
client links, embeds, passwords and expiry (#147).

Shared totals, comparisons, trends and reports omit historical events matching the site’s
current path exclusions. Changing those rules invalidates cached results on the next read.

| Link type | URL | Use it for |
| --- | --- | --- |
| Public stats page | `/share/{token}` | An open "our numbers" page. |
| Client link | `/share/{token}` | Reporting to one client. Usually with a password and/or expiry. |
| Embedded chart | `/embed/{token}` | An `<iframe>` on another website. Compact layout. |
| Traffic badge | `/api/shared/{token}/badge.svg` | A public SVG milestone badge (one total, coarse by default). See [BADGES.md](BADGES.md). |

## Creating a link

Open a site → **Settings** → **Read-only dashboards and embeds**, then choose:

- **Link type** and an optional **name** (shown as the page title).
- **Metrics**, any of: visitors, page views, sessions, bounce rate, visit duration, the traffic
  chart, and the top 10 rows of pages, referrers, countries, devices or campaigns.
- **Date range**: the last 7, 28, 30, 90 or 365 days, ending today in the site's timezone. Readers
  cannot change it.
- **Password** (optional, 8–200 characters) and **expiry date** (optional, up to two years ahead).
- **Attribution**: "Privacy-first stats by Slimlytics" in the footer. It's on by default; turn it off for white-label client links.
- **Client branding** (when the site is in a branded portfolio): your client's name, logo, color and
  footer, with metrics limited to that client's template. See [WHITE_LABEL.md](WHITE_LABEL.md).

The link URL (and, for embeds, the `<iframe>` code) appears **once**. Only a SHA-256 hash of the
token is stored, so copy it straight away. If you lose it, revoke the link and create a new one.

Viewers on a site can't see, create or revoke links. A site can have at most 50 active links.

Counts compare with the preceding period. Charts and tables include both visitors and views.
Check the site name, page paths and campaign labels for private information before publishing.
Exclusions change shared totals and rankings without deleting the underlying events.
Configure reverse proxies to omit or redact `/share/`, `/embed/`
and `/api/shared/` URLs from access logs. The frontend skips its analytics script on these pages.

## What is never shared

Share links serve only the aggregates listed above. The server builds the public response from an
explicit allowlist (`public_payload` in `backend/src/shares.rs`), so a field added to the private
dashboard later can't leak through a link. Links never expose:

- visitor lists, visitor timelines, or visitor or session IDs
- custom events and their properties, goals, funnels or conversions
- the live stream or the "online now" count
- CSV export, insights or briefs
- the site's ID or write/server/proxy keys (the visible site name may itself be a domain)

## Revocation, expiry and passwords

- **Revoke** in settings. The token is checked against the database on every request, so a revoked
  or expired link returns `404` on the very next request, including when its data is cached.
  Revocation is permanent.
- **Expired** links behave like revoked ones. They stay in the list marked *Expired*.
- **Passwords**: until the reader unlocks the link, a password-protected link returns only `{"locked": true, "kind", "attribution"}`. It reveals no site name, label or numbers.
  - Unlocking issues a 12-hour access token. It is HMAC-signed and bound to that link and its current password hash, and it's kept in the tab's `sessionStorage`.
  - Changing the password invalidates every existing unlock.
  - Unlock attempts are limited to 10 per minute per source IP per link and 120 per minute across the link.
- Unknown, malformed, revoked and expired tokens all return the same `404`.

## Caching and isolation

- Each link's payload is cached in memory for 60 seconds. The cache key is the link ID plus the link's `updated_at`, never the site, so:
  - two links on one site never see each other's metrics;
  - an edit takes effect on the next request.
- Responses carry `Cache-Control: no-store`, `Referrer-Policy: no-referrer` and
  `X-Robots-Tag: noindex, nofollow`. The pages also set `<meta name="referrer" content="no-referrer">`, so the token in the URL never leaks through the `Referer` header.
- Anonymous reads are limited to 120 requests per minute per source IP per link. The shared pages call the API
  with `credentials: "omit"` and never send a signed-in reader's session.

## Embedding

```html
<iframe src="https://YOUR-SLIMLYTICS/embed/TOKEN" title="Site stats" width="100%" height="420"
  style="border:0" loading="lazy" referrerpolicy="no-referrer"></iframe>
```

Slimlytics sends no `X-Frame-Options` or `frame-ancestors` restriction, so any site can frame
`/embed/*`. Anyone who can see the embedding page can also read the token from its source, so
treat embed links as public.

## API

All management routes need a session or an API token: `sites:read` to list, `sites:write` to change.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/api/sites/{id}/shares` | Owners and admins; never includes tokens. |
| `POST` | `/api/sites/{id}/shares` | `{kind, label?, metrics, rangeDays, password?, expiresAt?, attribution?, portfolioId?}` → `201`, includes `token` once. |
| `PATCH` | `/api/sites/{id}/shares/{shareId}` | Any of `label, metrics, rangeDays, password, expiresAt, attribution, portfolioId`. `null` clears the password, expiry or branding. Only the current brand owner with portfolio access can clear or replace branding. Expired or revoked links → `400`. |
| `POST` | `/api/sites/{id}/shares/{shareId}/revoke` | Idempotent. |
| `GET` | `/api/shared/{token}` | Anonymous. Send `x-share-access: <accessToken>` for password-protected links. |
| `POST` | `/api/shared/{token}/unlock` | `{password}` → `{accessToken, expiresAt}`; wrong password → `401`. |

Shared numbers come from the same queries as the private overview and reports (`overview_data` and `report_rows` in `backend/src/app.rs`). They show human traffic and compare against the previous period of equal length.

## Tests

```sh
cargo test --manifest-path backend/Cargo.toml --lib shares::        # pure rules
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test shares -- --include-ignored
cd frontend && npm test -- --run tests/shares.test.ts
```

The database test covers these with randomly generated fixture users and passwords:

- access boundaries: anonymous, non-member, viewer and foreign-site callers
- denied private fields
- per-link cache isolation and edits taking effect at once
- passwords, including that one link's unlock never opens another
- expiry, revocation, and cascading deletion with the site
