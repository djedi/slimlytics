# Installation checks and tracking health

Slimlytics can verify an installation on the live website and tell a quiet site from a broken
one. Both appear in the dashboard under **Settings → Collection** and are available over the API.

## Collection cadence

`GET /api/sites/{id}/collection-health` (any site member, or an API token with `sites:read`)
returns the existing counters plus a `cadence` object. Settings refreshes this every minute while visible; it never automatically fetches your website. Example:

```json
{
  "acceptedTotal": 4200,
  "lastAcceptedAt": "2026-12-20T08:00:00Z",
  "cadence": {
    "state": "outage",
    "lastEventAt": "2026-12-20T08:00:00Z",
    "silentMinutes": 180,
    "typicalGapMinutes": 1,
    "expectedEvents": 120.0,
    "windowEvents": 20000,
    "rejecting": false,
    "summary": "Likely outage: no events for 3 h, although recent traffic predicts about 120.",
    "remedies": ["Run the installation check …", "…"]
  }
}
```

The baseline covers up to 14 days ending at the last accepted event, starting no earlier
than site creation. It uses at most half the retention period so short-retention sites
still have time to detect silence. Silence does not move the window forward. Once any
part of the baseline crosses the retention cutoff, the estimate is inconclusive:
`delayed` with insufficient retained history, zero usable events and null gap and
expected count. This is not evidence of recovery. Increasing retention preserves the
previous cutoff until the baseline no longer overlaps possibly deleted history.
For sites edited before migration 0034, the previous retention is unknown, so history
before one day prior to the last edit is conservatively treated as unavailable.
Otherwise the rate predicts:

| Expected events during the silence | State |
| --- | --- |
| none received ever | `noData` |
| fewer than 3 | `healthy`, or `quiet` on a low-volume site (usual gap ≥ 1 h) that has been silent for over an hour |
| 3 to under 10 | `delayed` |
| 10 or more (Poisson chance of a true lull below 0.005%) | `outage` |
| no events in the window but older ones exist | `delayed` |

A collection rejection newer than the last accepted event, within 24 hours, sets `rejecting` and
raises `healthy`/`quiet` to `delayed`, with a remedy for the rejection code (for example an
origin missing from allowed origins). `delayed` and `outage` include the standard remedies.

The external probe in [MONITORING.md](MONITORING.md) can keep using `lastAcceptedAt`; `cadence.state`
gives a per-site signal that does not page for naturally quiet sites.

## Installation check

`POST /api/sites/{id}/installation-check` with an optional body `{"path": "/pricing"}`
(default `/`, no query string or fragment). Any site member may run it; API tokens need `sites:write`. Limited to 6 checks per site per minute (HTTP 429).

The server fetches `https://{site domain}{path}` and, on the final page's origin, the site's
first-party script path and beacon path. It returns `checks`, each `pass`, `warn`, `fail` or
`skip` with a `summary` and, when something needs fixing, a `remedy`:

| `id` | What it verifies |
| --- | --- |
| `page` | The page could be fetched (any failure, refusal or non-2xx ends the report here) |
| `scriptTag` | A Slimlytics script (first-party path, `/p/{key}/…` bootstrap, `data-write-key` tracker or inline `Slimlytics.init`) is in the served HTML |
| `duplicateScripts` | Only one tracker is installed |
| `firstPartyProxy` | The script loads through the site rather than directly from the analytics host |
| `scriptLoad` | The first-party script path returns JavaScript (HTML means the site's fallback page answered because the proxy route is missing) |
| `beacon` | The collection GET must return `status: ok` and the current `keyFingerprint` (SHA-256 of the UUID bytes). A generic or stale response cannot confirm routing. Check the proxy target and clear stale caches. |
| `writeKey` | Keys embedded in the page match the site's current write key; keys are reported only as their last four characters |
| `origin` | The final page origin is one of the site's allowed origins |
| `csp` | `Content-Security-Policy` headers and `<meta http-equiv>` policies allow the script (`script-src-elem`/`script-src`/`default-src`, including nonces and hashes under `'strict-dynamic'`) and its requests (`connect-src`/`default-src`) |
| `spa` | A client-side router (Next.js, Nuxt, SvelteKit, Angular, React, Gatsby, Vue) is detected; warns when `data-auto-track="false"` would leave route changes untracked |
| `ingestion` | An event arrived in the last 30 minutes. Open the page in a normal browser (automated browsers are recorded as bot traffic) and check again to confirm |

When an external script relies on hash authorization, each applicable policy must allow all
supported integrity hashes or authorize the script another way. A hash match gives a warning,
not proof that the served bytes match. Check the browser console for integrity errors.

An inline initializer's nonce or hash does not authorize the library that defines `Slimlytics`.
Under script restrictions, an allowed initializer therefore still gets a warning. Check the
browser console for blocked library loads and verify the collection URL in the Network panel.
For inline initialization, the check cannot determine `autoTrack` without running JavaScript.
On a detected SPA, navigate between routes and confirm one page view per change in the Network panel.

Classic `nomodule` fallbacks are ignored for modern browsers. For direct or inline installations
without a first-party bootstrap, `scriptLoad` and `beacon` skip the proxy results. Use the browser
Network panel to verify the actual script and collection requests.
The page is inspected as served; scripts injected later by a tag manager are not visible to the
check, so the `scriptTag` remedy says to confirm the tag manager fires.

### Destination guard

The check never becomes a general-purpose fetcher:

* Only the site's domain or its `www.`/apex twin, over HTTPS on port 443, without
  credentials in the URL. Callers supply a path only; the host comes from the site record.
* Every address the host resolves to must be public (loopback, private, link-local including
  `169.254.169.254`, CGNAT, unique-local, documentation and multicast ranges are refused). The
  connection is pinned to the validated address set so fallback works without a second DNS lookup.
* Redirects are followed manually, at most 3, and every hop is re-validated with the same rules;
  a redirect to another host or a private address ends the check.
* Bodies are capped (1 MiB page, 64 KiB probes) with 5 s connect and 10 s total timeouts. No
  cookies or credentials are sent. Partial or oversized responses produce an inconclusive
  warning, not a missing-script or key failure. Inspect the full response in browser DevTools.

## Free tracker detector (public)

`/tools/tracker-check` is a no-account diagnostic for any website. It reports which analytics,
tag-manager, product-analytics, session-replay and advertising vendors a page loads, installation
findings, the check's limits, and a setup call to action (create a site; or, when Slimlytics is
already installed, open the full installation check above).

* **Browser-local first.** Pasting the page source runs the detector in the browser
  (`frontend/src/lib/tracker-detector.ts`); nothing is uploaded.
* **Server fallback.** `POST /api/tools/tracker-check` with `{"url": "example.com/pricing"}`
  (unauthenticated). The URL is upgraded to HTTPS and its query string and fragment are dropped.
  It reuses the destination guard above with the submitted host as the "site": public addresses
  only, port 443, no credentials, at most 3 redirects to the same host or its `www.`/apex twin,
  1 MiB and 10 s caps. IP literals and single-label hosts are rejected with 400.
* **Rate limits:** 5 checks per client per minute (keyed by a keyed SHA-256 of the client IP,
  in memory only), 10 per destination per minute, 120 overall; 429 beyond that.
* **Nothing stored.** The body is scanned in memory and dropped. Responses contain only vendor
  ids, the built-in signature that matched (never page text) and loader counts.

Findings: `detected`, `noTracker`, `slimlytics`, `multipleAnalytics`, `duplicateTag`, `retiredVendor`
(Universal Analytics), `tagManager`, `consent` (vendors that typically set cookies/IDs), and on
the server `page` (fetch refused/failed, or no non-empty HTTP 200 response labeled
`text/html` or `application/xhtml+xml`) or `truncated`. Signatures live in
`backend/src/tracker_signatures.json`; `frontend/src/lib/tracker-signatures.json` must be an
identical copy (enforced by `tests/tracker-detector.test.ts`). Detection is static: tags
injected at runtime and self-hosted or renamed trackers can be missed.

## Testing

```sh
cd backend
cargo test --lib tracking_setup              # cadence, page diagnosis, guard + local redirect server
TEST_DATABASE_URL=postgres://… cargo test --test tracking_health -- --ignored   # HTTP, permissions, rate limit
cargo test --lib detector                    # vendor detection, URL rules, guarded scan + local redirect server
cargo test --test tracker_detector           # public endpoint: refusals, rate limits (no DB needed)
cd ../frontend && npm test -- --run tests/tracking-health.test.ts tests/tracker-detector.test.ts
```

The DB tests generate their passwords and signing secrets at runtime and only need a disposable
PostgreSQL database.
