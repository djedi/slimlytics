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

## Destinations: Slack, Discord, Telegram and webhooks

Besides each rule's own channel, you can forward your alerts to chat apps or your own endpoint.
Open **Account → Alert destinations** and add one:

| Type | What to paste | Where to get it |
| --- | --- | --- |
| Slack | Incoming webhook URL `https://hooks.slack.com/services/…` | Slack app → *Incoming Webhooks* |
| Discord | Webhook URL `https://discord.com/api/webhooks/<id>/<token>` | Channel settings → *Integrations → Webhooks* |
| Telegram | Bot token `123456:ABC…` and a chat id (`-100…` or `@channel`) | @BotFather; add the bot to the chat |
| Webhook | Any public `https://` URL on port 443 | Your service |

**Filters.** Each destination receives the alerts you have turned on that match all of its filters:
*sites* (none ticked = every site you own or administer), *alert types* (none = all) and *send*
(alerts, recoveries or both). Changing filters or replacing credentials starts a new delivery
window: older notifications, including pending retries, are not sent under the new settings.

**Who can send.** Destinations are personal and need a signed-in session (API tokens cannot list or
change them, since they hold credentials). Because they send site figures outside Slimlytics, only
alerts for sites where you are an **owner or admin** are forwarded; a site filter may only name such
sites, and the check is repeated at delivery time, so losing the role stops delivery.

**Validation.** Slack and Discord URLs must be their services' webhook endpoints, Telegram tokens
and chat ids must have the right shape, and webhook URLs must be public HTTPS hosts (loopback,
private, link-local and IPv6-literal private addresses are refused, and DNS is re-checked before
each request; redirects are not followed).

**Secrets.** URLs and bot tokens are encrypted (AES-256-GCM) and never returned by the API; the
list shows only a hint such as `hooks.slack.com` or `bot 123456 → chat -100…`. Stored errors are
redacted of the credential and of any token-like string.

**Test delivery.** *Send test* queues one `slimlytics.test` message (one attempt, sent within a
minute under normal load); use *Refresh deliveries* to see its result. One test may be outstanding at a time (`429`).

**Delivery, rate limits and retries.** Every minute the worker (`destinations::deliver_destinations`)
copies new notifications into a per-destination queue, at most once each, then sends them in order.
`429` responses wait for `Retry-After` (header, or Telegram/Discord body field), capped at one
hour; timeouts, network errors, `408`, `425` and `5xx` back off 1, 4, 16 and 64 minutes. After 5
attempts the delivery is `failed`. Other `4xx` responses fail at once. `401`, `403`, `404` or `410`
(a deleted webhook or revoked token) **pause the destination** immediately, as do 3 consecutive
failed deliveries; fix it and press **Resume**.

**Pause, rotate, revoke, delete.** *Pause* cancels queued deliveries; *Resume* forwards only alerts
raised afterwards. *Rotate secret* (webhooks) issues a new signing secret and invalidates the old one.
Retryable requests keep their backoff and attempt count across rotation and use the new key on retry.
*Revoke* erases the stored credential, cancels queued deliveries and cannot be undone; a revoked
destination can only be deleted. Chat messages contain one line (site name, domain and alert
title) with Slack control characters escaped, Discord mentions disabled and Telegram sent as
plain text.

### Verifying generic webhooks

Each request carries:

```
x-slimlytics-delivery: <uuid>              # stable across retries; deduplicate on it
x-slimlytics-timestamp: <unix seconds>
x-slimlytics-signature: v1=<base64url(HMAC-SHA256(secret, "<timestamp>.<raw body>"))>
```

Recompute the signature over the raw body, compare in constant time and reject timestamps more
than five minutes old. The body is the alert payload below plus `deliveryId`. (Rule-level webhooks
from the *Send to* setting keep their original `sha256=` body signature.)

```python
import base64, hashlib, hmac, time
def verify(secret: str, headers, body: bytes) -> bool:
    ts = headers["x-slimlytics-timestamp"]
    mac = hmac.new(secret.encode(), f"{ts}.".encode() + body, hashlib.sha256).digest()
    expected = "v1=" + base64.urlsafe_b64encode(mac).rstrip(b"=").decode()
    return hmac.compare_digest(expected, headers["x-slimlytics-signature"]) and abs(time.time() - int(ts)) < 300
```

### Destination API

Session only; see `docs/openapi.json`.

* `GET /api/account/alert-destinations` — destinations with their five latest deliveries.
* `POST /api/account/alert-destinations` — `{ kind, name, url | botToken+chatId, siteIds, kinds, transitions }`
  → `201` (webhooks include `signingSecret` once). At most 20 per user.
* `PATCH /api/account/alert-destinations/{id}` — any of `name`, `enabled`, filters, or a replacement credential.
* `POST …/{id}/test` → `202`; `POST …/{id}/rotate-secret`; `POST …/{id}/revoke`; `DELETE …/{id}` → `204`.
* Changes to revoked destinations, and tests of paused ones, return `400`.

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
| `notFoundSpike` | % increase (100) | Custom events named `404`, `notFound`, `not_found`, `pageNotFound` or `page_not_found` (≥10 in 24 h) exceed the daily average | the site sends such custom events (for example from its error page, or the tracker's `notFound` automatic event; see [AUTO_EVENTS.md](AUTO_EVENTS.md#404-pages)) |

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

# Destinations (#146)
cargo test --manifest-path backend/Cargo.toml --lib destinations   # validation, signing, redaction, 429/5xx/4xx
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test alert_destinations -- --include-ignored
cd frontend && npx vitest run tests/alert-destinations.test.ts
```

The integration tests use only generated users, passwords and sites in a disposable database. The
destination test never opens a network connection: a local scripted transport records each request
and answers with success, `429` + `Retry-After`, `5xx`, `404` or a connection error, and every
webhook URL and bot token in it is generated at runtime.
