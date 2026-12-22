# Revenue attribution

Your server reports conversions and refunds to Slimlytics. The **Revenue by channel** panel in **Insights** then shows visitors, customers, conversions, gross and net revenue, and revenue per visitor for each channel, with a separate table per currency. The panel adds to the existing goals and revenue reporting. It does not change billing.

## Conversion webhook

The webhook uses the site's server key, the same one [server ingestion](SERVER_INGESTION.md) uses. You can find it in **Settings → Server collection**. Browser write keys are rejected.

```text
POST https://slimlytics.com/api/conversions
Content-Type: application/json
X-Slimlytics-Server-Key: {serverWriteKey}
```

```json
{
  "idempotencyKey": "order:4821",
  "eventName": "purchase",
  "amount": 49.0,
  "currency": "USD",
  "occurredAt": "2026-12-21T18:30:00Z",
  "customerId": "cus_8f2",
  "clientIp": "203.0.113.20",
  "userAgent": "Mozilla/5.0 (…)"
}
```

| Field | Notes |
| --- | --- |
| `idempotencyKey` | Required. 8–128 letters, digits, `-`, `_`, `.`, `:`. Unique per site. |
| `type` | `conversion` (default) or `refund`. |
| `eventName` | Default `purchase`. Same rules as server ingestion (1–64 of `[A-Za-z0-9_.-]`, not `pageview`). If a [goal](API.md) has this event name, the report shows the goal's name. |
| `amount`, `currency` | Required. `amount` is 0 to 1,000,000,000,000. `currency` is a three-letter code and is stored in upper case. |
| `occurredAt` | Defaults to now. Conversions can be at most 7 days old and refunds at most 400 days old. Timestamps more than 5 minutes in the future are rejected. |
| `customerId` | Optional. It is stored only as an HMAC keyed by the site, so the same customer on two sites produces unrelated values. Customers are counted by this value, or by visitor or conversion when it is absent. |
| `clientIp`, `userAgent` | Optional, and must be sent together. They are used for attribution only when it is enabled, then discarded. |
| `refundOf` | Required for refunds. It is the `idempotencyKey` of the conversion being refunded. |

Only send consented activity. Respect DNT and Sec-GPC on the original request. Use opaque order keys, not personal identifiers. Retry with the same key and original timestamp within the accepted window. Client IP and User-Agent are transient lookup hints, not part of duplicate comparison. Keys expire with the stored records.

Amounts are stored to four decimal places. The panel labels events with the first matching event-only goal alphabetically. It does not synthesize tracker events or count webhook sales again as browser goal completions. Path-specific goals require a tracked page. Refunds use their own `occurredAt` (default: receipt time).

Responses:

- `201 {"id","duplicate":false,"channel"}`: the conversion or refund was recorded.
- `200 {"duplicate":true,…}`: a retry of an identical payload. Nothing changes.
- `409`: the key was already used with a different payload.
- `400`: the payload is invalid, `refundOf` is unknown, the refund's currency differs from the sale's, or refunds would exceed the sale amount.
- `401`: the server key is missing or wrong. `429`: the request was rate limited.

A refund takes the channel, visitor and event of the sale it refunds. Its timestamp cannot precede the sale. Partial refunds are allowed, as long as all refunds together stay within the sale amount.

## Opt-in first-party attribution

Attribution is **off by default**. While it is off, every conversion is recorded with the `unknown` channel. Owners and editors can turn it on or off with **Enable attribution** in the panel, or with:

```text
PUT /api/sites/{siteId}/revenue-attribution   {"enabled": true}
```

Viewers get `403`. Non-members get `404`.

When attribution is on, the backend derives the visitor's ID from `clientIp` and `userAgent` with the same rotating, site-keyed HMAC that the tracker and server ingestion use. It then finds that visitor's most recent session on this site at or before the conversion, and credits the session's landing channel: `ai`, `search`, `direct` or `other`, as defined in [AI visibility](AI_VISIBILITY.md). The conversion is recorded as `unknown` if no matching session exists. That covers a missing IP or User-Agent, no recorded visit, an ad-blocked tracker, or a visit on an earlier day, because visitor IDs rotate daily. Turning attribution off affects new conversions only.

Privacy: the raw IP, User-Agent and customer ID are never stored. IDs are scoped to the site, so nothing links visitors or customers across sites. No cookies are used. Do not send personal data in any field. Conversions follow the site's retention period, and refunds are deleted along with their sale.

## Report

`GET /api/sites/{siteId}/revenue-attribution?from=YYYY-MM-DD&to=YYYY-MM-DD` is available to any site member. The response has `enabled`, `canEdit`, `currencies` and `limits`, plus a `byCurrency` entry for each currency. Each entry contains:

- `channels`: one row per channel (`ai`, `search`, `direct`, `other`, `unknown`) with `visitors`, `customers`, `conversions`, `grossRevenue`, `refunds`, `netRevenue` and `revenuePerVisitor`. `visitors` and `revenuePerVisitor` are `null` for `unknown`, which has no sessions. `revenuePerVisitor` is also `null` when a channel has no visitors.
- `total`: the same figures across all channels, with distinct customers and visitors.
- `events`: conversions and net revenue for each event name, with the matching goal's name when one exists.

Visitors come from sessions with a human page view in the range. The first human page view determines the channel even if it precedes the local date boundary. Currencies are never converted or added together.

## Tests

```bash
cargo test --manifest-path backend/Cargo.toml --lib revenue
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test revenue_attribution -- --include-ignored
cd frontend && npm test -- tests/revenue-attribution.test.ts
```
