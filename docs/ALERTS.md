# Alerts and notifications

Slimlytics can tell you when something on a site changes: traffic jumps or falls, tracking stops,
a first visitor or conversion arrives, revenue passes a milestone, bots surge, Google rankings
slip, a Search Console or Bing connection needs reconnecting, a new referrer appears, or "page not
found" views spike.

Alerts are **opt-in and personal**. Nothing is checked until you turn an alert on, and the rules
you set are yours alone: teammates on the same site choose their own.

## Setting up

Open **Account → Alerts**, pick a site, and tick the alerts you want. For each you can set:

| Setting | Meaning |
| --- | --- |
| Threshold | What counts as a problem, in the unit shown (see below). |
| Cooldown | Minutes after an alert fires during which it will not fire again (0–10080). |
| Send to | **In app** (listed under *Recent notifications*) or **Webhook** (owners and admins only). |

When you save a webhook alert, the response shows its signing secret once. Each delivery is a
JSON `POST` with `x-slimlytics-signature: sha256=<base64url HMAC-SHA256 of the body>`. Webhook
URLs must be public `https://` hosts on port 443 (the same rules as scheduled report webhooks).

## Alert kinds

| Kind | Threshold (default) | Fires when | Available when |
| --- | --- | --- | --- |
| `trafficSpike` | % increase (100) | Human page views in the last 24 h exceed the prior 7-day daily average by the threshold | ≥3 days of history and ≥20 views/day baseline |
| `trafficDrop` | % decrease (50) | Last 24 h is below the daily average by the threshold | as above |
| `staleTracking` | hours (24) | No event accepted for that long | the site has received an event |
| `firstVisitor` | — | The first human page view | always (fires once) |
| `firstConversion` | — | The first goal completion | always (fires once) |
| `revenueMilestone` | amount (1000) | Non-bot revenue in the site's rolling retention window reaches the amount (currencies summed as recorded, not lifetime revenue) | once per distinct threshold; extending retention cannot restore deleted events |
| `botSpike` | % increase (200) | Bot requests in the last 24 h (≥50) exceed the daily average by the threshold | ≥3 days of history |
| `rankingDrop` | positions (3) | Impression-weighted average Google position over the last 7 days is worse than the 28 days before by the threshold | Search Console connected with ≥50 impressions in each period |
| `googleAuthFailure` | — | The Search Console connection's last error is an authorization error (expired, revoked, reconnect needed) | Search Console connected |
| `bingAuthFailure` | — | Same for Bing Webmaster Tools | Bing connected |
| `newReferrer` | visitors (10) | A referrer host not seen in the previous 30 days sends that many visitors in 24 h (own and internal domains excluded) | ≥31 days of history and retention |
| `notFoundSpike` | % increase (100) | Custom events named `404`, `notFound`, `not_found`, `pageNotFound` or `page_not_found` (≥10 in 24 h) exceed the daily average | the site sends such custom events (for example from its error page) |

A signal that is not available is shown on the rule as *Not available for this site yet*; it never
fires an alert.

## How alerts behave

* **Evaluation** runs every five minutes in the backend (`alerts::evaluate_alerts`). Each site is
  measured once for all of its enabled rules. Delivery runs independently every minute.
  New referrers are selected by visitor count, one unseen host per check, subject to the
  rule cooldown while the host qualifies. A host already notified in the last day is skipped.
* **Deduplication.** A rule fires when its signal starts, not on every check. Each firing is an
  *episode*; each notification has a unique key of rule, episode and transition, and the rule's
  state row is locked during evaluation, so repeated or overlapping runs never queue duplicates.
* **Cooldown.** If a rule fires again within its cooldown after the previous firing, the new
  firing is suppressed (recorded as `lastSuppressedAt`).
* **Recovery.** When a firing signal clears you receive a *recovered* notification. One-shot
  alerts (first visitor, first conversion, revenue milestone) and new referrers do not recover.
* **Durable queue and retries.** Notifications are stored in `alert_notifications` before any
  delivery is attempted. A worker claims due notifications with a short lease (`FOR UPDATE SKIP
  LOCKED`), so a crashed worker's claim is picked up again. Failed webhooks are retried after 1,
  4, 16, 64 and 256 minutes (capped at 6 h); after 6 attempts the notification is marked
  `failed`, and you can press **Retry** (or `POST /api/account/notifications/{id}/retry`).
  Delivery is ordered within each rule. A recovery waits for its trigger even during backoff.
  An exhausted delivery pauses later deliveries for that rule until you retry, correct the
  destination or turn off the rule. Other rules continue independently.
* **Tenant isolation.** Rules reference the membership that allows them; removing someone from a
  site deletes their rules, state and queued notifications. Evaluation and delivery re-check
  membership, the API only ever returns the caller's rules and notifications, and other users'
  notifications are reported as not found.
* **Privacy.** Payloads carry only aggregate figures (counts, positions, a referrer host), the
  site's name and domain, and a dashboard link — never visitor identifiers, emails, IPs or form
  values.

## API

All routes need a signed-in session or an API token (`analytics:read` for `GET`, `analytics:write`
otherwise). Only owner/admin sessions can configure webhooks or see destinations. Disabling a rule
cancels outstanding work. Re-enabling restores undelivered one-shot milestones and checks
recurring conditions afresh. Changing destinations moves pending, in-flight and failed
notifications to the new destination with a fresh retry budget. Delivered
notifications are not replayed. An HTTP request already sent cannot be recalled.
Webhook delivery is at least once: deduplicate repeated bodies after a worker crash.

* `GET /api/sites/{siteId}/alerts` — every kind with your settings and its latest state.
* `PUT /api/sites/{siteId}/alerts/{kind}` — `{ enabled, threshold, cooldownMinutes, channel, webhookUrl }`;
  omitted fields keep their current (or default) values.
* `GET /api/account/notifications?limit=50` — your notifications with delivery status, plus `unread`.
* `POST /api/account/notifications/{id}/retry` — requeue a `failed` notification.
* `POST /api/account/notifications/{id}/read` — mark read.

Example webhook payload:

```json
{
  "type": "slimlytics.alert",
  "schemaVersion": "2026-12-21",
  "kind": "trafficDrop",
  "transition": "triggered",
  "site": { "id": "…", "name": "Example", "domain": "example.com" },
  "title": "Traffic down 90% in the last day",
  "value": 10,
  "threshold": 50,
  "unit": "percent",
  "detail": { "lastDay": 10, "dailyBaseline": 100, "changePercent": -90 },
  "occurredAt": "2026-12-21T09:00:00Z",
  "link": "/app/…"
}
```

## Testing

```sh
cargo test --manifest-path backend/Cargo.toml --lib alerts          # decisions, thresholds, backoff
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test alerts -- --include-ignored
cd frontend && npx vitest run tests/alerts.test.ts
```

The integration test uses only generated users, passwords and sites in a disposable database.
