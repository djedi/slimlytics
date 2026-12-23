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

## Stripe adapter

If you sell through Stripe, you can connect a Stripe webhook instead of calling the conversion webhook yourself. The adapter is **off until you connect it**. It sends Stripe events through the same pipeline as `POST /api/conversions`, with the same validation, idempotency, refund rules, currencies and opt-in attribution.

Slimlytics never asks for or stores a Stripe API key. It only receives events that Stripe signs. It never calls Stripe, so it **cannot change subscriptions, issue refunds or charge customers**.

### Setup

Owners and editors set this up in **Insights → Stripe sales and refunds**. Viewers can see the status but cannot change it.

1. Click **Connect Stripe**. Leave **Live mode** unchecked to start with sandbox (test-mode) events. Slimlytics shows a webhook endpoint URL, `https://…/api/integrations/stripe/{connectionId}/webhook`.
2. In Stripe (sandbox first), open **Developers → Webhooks**, add that URL as an endpoint, and select these events: `checkout.session.completed`, `checkout.session.async_payment_succeeded`, `invoice.paid`, `refund.created` and `refund.updated`.
3. Copy the endpoint's signing secret (`whsec_…`) and paste it into **Webhook signing secret**. Slimlytics refuses every event until you do. It also rejects anything that is not a `whsec_` secret, such as an API key.
4. Send a test event from Stripe. The panel shows the last event's type, time and outcome (`recorded`, `duplicate`, `deferred`, `ignored` or `rejected`, with a reason), along with any refunds that are waiting for their sale.

To switch to live mode, disconnect, then connect again with **Live mode** checked, and add the new URL to a live-mode Stripe endpoint. Sandbox events use separate `test:` keys and are excluded from revenue reports even after disconnect. Click **Refresh status** to check delivery.

**Disconnect** deletes the connection, the encrypted secret and any held refunds. The endpoint URL stops working (`404`), and the revenue already recorded is kept. Connecting again issues a new URL. Remove the old endpoint in Stripe as well.

The same steps are available through the API:

```text
GET    /api/sites/{siteId}/integrations/stripe
PUT    /api/sites/{siteId}/integrations/stripe   {"liveMode": false}                       → issues webhookPath
PUT    /api/sites/{siteId}/integrations/stripe   {"signingSecret": "whsec_…", "liveMode": false}
DELETE /api/sites/{siteId}/integrations/stripe
```

Use **Replace signing secret** or `PUT` with a new `signingSecret` in the same mode to rotate it without losing the URL or pending refunds. Viewers cannot see the endpoint URL and get `403` on `PUT` and `DELETE`. Non-members get `404`. Responses never include the secret.

### How events map

| Stripe event | Recorded as |
| --- | --- |
| `checkout.session.completed` / `…async_payment_succeeded` with `mode=payment` and `payment_status=paid` | Conversion `purchase`, key `stripe:{payment_intent}`, amount `amount_total` |
| `invoice.paid` with `amount_paid > 0` | Conversion `subscription_payment`, key `stripe:{payment_intent}`, or `stripe:{invoice id}` when the invoice has no payment intent |
| `refund.created` / `refund.updated` with `status=succeeded` | Refund, key `stripe:{refund id}`, `refundOf` `stripe:{payment_intent}` |
| Everything else, including unpaid sessions, subscription-mode checkouts (counted from their invoices), pending refunds and events from the other mode | Ignored with `200` |

Amounts are converted from Stripe's minor units with each currency's exponent. JPY, KRW and other zero-decimal currencies are used as is, and BHD, KWD and other three-decimal currencies are divided by 1,000. Currencies are never converted into each other. The Stripe customer ID, when present, is stored only as the site-keyed HMAC described above.

### Delivery, retries and ordering

- **Authenticity.** Every request must carry a valid `Stripe-Signature` for this connection's secret, with a timestamp within 5 minutes. Missing, forged, tampered or stale requests get `400`. Unknown or disconnected endpoints get `404`.
- **Tenant isolation.** Each site has its own unguessable endpoint and its own secret, stored encrypted. An event can only be recorded for the site whose endpoint and secret it matches.
- **Retries.** Stripe redeliveries use the same keys and payloads, so they are recorded as `duplicate`. `refund.created` followed by `refund.updated` for the same refund counts once.
- **Out-of-order refunds.** A refund that arrives before its sale is held (`deferred`) and applied as soon as the sale arrives. If Stripe created the refund before generating the paid Checkout notification, the refund is reported at the recorded sale time, never before it.
- **Permanent failures**, such as a refund that would exceed its sale, a currency mismatch, or a sale older than the 7-day conversion window, return `200` with `status: "rejected"` so Stripe stops retrying. The reason appears in the setup status. Database failures return `5xx`, so Stripe retries those later.

### Attribution and missing attribution

Stripe does not see the visitor's browser, so Stripe sales are recorded with the `unknown` channel unless both of these are true:

1. First-party attribution is enabled for the site.
2. Your server copied the buyer's request IP and User-Agent into the Checkout Session's metadata, as `slimlytics_client_ip` and `slimlytics_user_agent`. For invoices, use the invoice or subscription metadata.

Slimlytics uses these values only to derive the rotating visitor ID, then discards them. They are, however, stored in your Stripe account, so add them only with the visitor's consent and under your own privacy policy. If either value is missing, or the visit was on an earlier UTC day, the sale is recorded as `unknown`.

### Limits

- Payments without Checkout or invoices, such as bare PaymentIntents, are not read, and neither are disputes.
- The adapter reads a direct payment intent or a single paid entry in `payments.data`. If an invoice lacks an unambiguous payment intent, its sale is keyed by invoice ID. A refund of that sale cannot be linked to it and stays in the pending-refunds count. Disconnecting clears pending refunds.
- The conversion window is 7 days. Stripe retries for up to 3 days, so normal retries fit.

## Paddle adapter

If you sell through Paddle Billing, you can connect a Paddle notification destination. Like the Stripe adapter it is **off until you connect it**, uses the same pipeline (validation, idempotency, refund rules, currencies, opt-in attribution, held out-of-order refunds), and is configured per site.

Slimlytics never asks for or stores a Paddle API key and never calls Paddle. It only receives notifications that Paddle signs, so it **cannot change subscriptions, issue refunds or charge customers**.

### Setup

Owners and editors use **Insights → Paddle sales and refunds** (viewers see status only).

1. Click **Connect Paddle**. Leave **Live mode** unchecked to use your Paddle **sandbox** account first. Slimlytics shows `https://…/api/integrations/paddle/{connectionId}/webhook`.
2. In Paddle (sandbox first), open **Developer tools → Notifications → New destination**, choose **Webhook**, paste that URL, and select `transaction.completed`, `adjustment.created` and `adjustment.updated`.
3. Copy the destination's **secret key** and paste it into **Notification secret key**. Every notification is refused until you do. Values containing `apikey` (Paddle API keys) are rejected.
4. Use Paddle's **Send test** / notification simulator. The panel shows the last notification's type, time and outcome and any refunds waiting for their sale.

Paddle sandbox and live are separate accounts with separate secret keys, and notifications do not say which environment sent them, so the mode is the connection's. To go live, disconnect and connect again with **Live mode** checked, then create a destination in the live account. Sandbox sales use `test:` keys and are excluded from reports. **Disconnect** deletes the connection, the encrypted key and Paddle's held refunds (a Stripe connection on the same site is untouched); the URL then returns `404` and recorded revenue is kept.

```text
GET    /api/sites/{siteId}/integrations/paddle
PUT    /api/sites/{siteId}/integrations/paddle   {"liveMode": false}                     → issues webhookPath
PUT    /api/sites/{siteId}/integrations/paddle   {"secretKey": "…", "liveMode": false}
DELETE /api/sites/{siteId}/integrations/paddle
POST   /api/integrations/paddle/{connectionId}/webhook    (Paddle-Signature required)
```

Permissions, secret rotation (a new `secretKey` in the same mode keeps the URL and held refunds) and responses that never include the secret work as for Stripe.

### How notifications map

| Paddle notification | Recorded as |
| --- | --- |
| `transaction.completed` with `status=completed` and a positive `details.totals.grand_total` (or `total`) | Conversion `purchase`, or `subscription_payment` when it has a `subscription_id` / recurring origin; key `paddle:{txn id}`; completion `occurred_at` (fallback `billed_at`) |
| `adjustment.created` / `adjustment.updated` with `action` `refund` or `chargeback` and `status=approved` | Refund, key `paddle:{adj id}`, `refundOf` `paddle:{transaction_id}`, amount `totals.total` |
| Everything else (pending-approval or rejected adjustments, credits, zero-total transactions, other types) | Ignored with `200` |

Refunds use the first approved notification’s `data.updated_at` (fallback: `occurred_at`, then `data.created_at`), not the date a pending refund was requested. Later updates do not move a recorded refund to another day.

Paddle amounts are strings in the currency's lowest denomination and are converted with the same exponents as Stripe (JPY and KRW are whole units). Currencies are never converted into each other. `customer_id` is stored only as the site-keyed HMAC.

### Delivery, retries and ordering

- **Authenticity.** Requests need a valid `Paddle-Signature` (`ts=…;h1=…`, HMAC-SHA256 of `ts:body` with the connection's secret key) with `ts` within 5 minutes. Several `h1` values are accepted during Paddle's secret rotation. Missing, forged, tampered or stale requests get `400`; unknown or disconnected endpoints get `404`.
- **Tenant isolation, retries, out-of-order refunds and permanent failures** behave as described for Stripe: redeliveries are `duplicate`; `adjustment.created` then `adjustment.updated` for the same adjustment counts once; an approved refund before its transaction is held (`deferred`) and applied when the sale arrives; rule violations return `200` with `status: "rejected"`, while database failures return `5xx` so Paddle retries.

### Attribution

Paddle sales are `unknown` unless attribution is enabled and you pass the buyer's request IP and User-Agent as transaction `custom_data` keys `slimlytics_client_ip` and `slimlytics_user_agent` (for example via Paddle.js `customData` or when creating the transaction server-side). The same consent caveats as Stripe metadata apply: these values live in your Paddle account.

### Limits

- Only Paddle Billing notifications are read; Paddle Classic alerts are not supported.
- Credits, credit-note-only adjustments and `chargeback_reverse` are ignored, so a reversed chargeback stays counted as a refund.
- The conversion window is 7 days; Paddle's retry schedule fits within it.

## Lemon Squeezy adapter

If you sell through Lemon Squeezy, you can connect a store webhook. Like the other adapters it is **off until you connect it**, uses the same pipeline (validation, idempotency, refund rules, currencies, opt-in attribution, held out-of-order refunds), and is configured per site.

Slimlytics never asks for or stores a Lemon Squeezy API key and never calls Lemon Squeezy. It only receives webhooks signed with a secret you choose, so it **cannot change subscriptions, issue refunds or charge customers**.

### Setup

Owners and editors use **Insights → Lemon Squeezy sales and refunds** (viewers see status only).

1. Click **Connect Lemon Squeezy**. Leave **Live mode** unchecked to start with your store's **test mode**. Slimlytics shows `https://…/api/integrations/lemonsqueezy/{connectionId}/webhook`.
2. In Lemon Squeezy (test mode first), open **Settings → Webhooks → +**, paste that URL, and select `order_created`, `order_refunded`, `subscription_payment_success` and `subscription_payment_refunded`.
3. Generate a random **signing secret** of 16–40 printable characters (for example `openssl rand -hex 16`), enter it in Lemon Squeezy and paste the same value into **Webhook signing secret**. Every webhook is refused until you do. Values starting with `eyJ` (Lemon Squeezy API keys) are rejected.
4. Make a test-mode purchase (or use **Send test webhook**). The panel shows the last webhook's event, time and outcome and any refunds waiting for their sale.

Webhooks carry `meta.test_mode`; it must match the connection (`liveMode=false` accepts only test-mode webhooks and vice versa), anything else is `ignored`. Test-mode sales use `test:` keys and are excluded from reports. To go live, disconnect and connect again with **Live mode** checked. **Disconnect** deletes the connection, the encrypted secret and Lemon Squeezy's held refunds (other providers on the same site are untouched); the URL then returns `404` and recorded revenue is kept.

```text
GET    /api/sites/{siteId}/integrations/lemonsqueezy
PUT    /api/sites/{siteId}/integrations/lemonsqueezy   {"liveMode": false}                          → issues webhookPath
PUT    /api/sites/{siteId}/integrations/lemonsqueezy   {"signingSecret": "…", "liveMode": false}
DELETE /api/sites/{siteId}/integrations/lemonsqueezy
POST   /api/integrations/lemonsqueezy/{connectionId}/webhook    (X-Signature required)
```

### How webhooks map

| Lemon Squeezy webhook | Recorded as |
| --- | --- |
| `order_created` with `status` `paid` (or already `refunded`/`partial_refund`) and positive `total` | Conversion `purchase`, key `lemonsqueezy:order:{id}`, time `created_at` |
| `subscription_payment_success` with a non-`initial` `billing_reason` | Conversion `subscription_payment`, key `lemonsqueezy:subscription-invoice:{id}` |
| `subscription_payment_success` with `billing_reason=initial` | Ignored: the subscription's first payment is already counted by its `order_created` |
| `order_refunded` / `subscription_payment_refunded` with positive `refunded_amount` | Refund of the order / invoice, key `…:{id}:refunded:{refunded_amount}`, time `refunded_at` |
| Everything else (unpaid, zero total, wrong mode, other events) | Ignored with `200` |

Lemon Squeezy reports the **cumulative** `refunded_amount`. Slimlytics records only the part not yet recorded for that sale: refunds of 20.00 then 50.00 total record 20.00 and 30.00. A redelivery is a `duplicate`; a late webhook with a smaller or equal total is `ignored`. Amounts are integers in the lowest denomination, converted with the same exponents as Stripe; currencies are never converted. `customer_id` is stored only as the site-keyed HMAC.

### Delivery, retries and ordering

- **Authenticity.** Requests need `X-Signature`: hex HMAC-SHA256 of the raw body with the connection's signing secret, compared in constant time. Missing, forged or tampered requests get `400`; unknown or disconnected endpoints get `404`.
- **Tenant isolation, retries, out-of-order refunds and permanent failures** behave as for Stripe: each site has its own URL and secret; a refund before its order is held (`deferred`) and applied, cumulatively, when the sale arrives; rule violations return `200` with `status: "rejected"`, database failures `5xx` so Lemon Squeezy retries.

### Attribution

Sales are `unknown` unless attribution is enabled and you pass the buyer's request IP and User-Agent as checkout custom data `slimlytics_client_ip` and `slimlytics_user_agent` (`checkout[custom][…]` on checkout links or `checkout_data.custom` in the API). They arrive as `meta.custom_data`. The same consent caveats as Stripe metadata apply.

### Limits

- Lemon Squeezy signs no timestamp, so a captured webhook can be replayed; replays only ever produce `duplicate` because every key is idempotent.
- `subscription_payment_refunded` for an `initial` invoice is ignored; that refund counts only if Lemon Squeezy also sends `order_refunded` for the order.
- Lemon Squeezy reports no chargebacks or disputes as webhooks; they are not counted.
- Signing secrets shorter than 16 characters (allowed by Lemon Squeezy) are refused to keep HMAC keys strong.

## RevenueCat adapter

If you sell in-app purchases or subscriptions through RevenueCat, you can connect a RevenueCat webhook. Like the other adapters it is **off until you connect it**, uses the same pipeline (validation, idempotency, refund rules, currencies, opt-in attribution, held out-of-order refunds), and is configured per site.

Slimlytics never asks for or stores a RevenueCat API key and never calls RevenueCat. It only receives webhooks, so it **cannot change subscriptions, grant entitlements, issue refunds or charge customers**.

### Setup

Owners and editors use **Insights → RevenueCat sales and refunds** (viewers see status only and never the webhook URL).

1. Click **Connect RevenueCat**. Leave **Live mode** unchecked to start with the **sandbox** environment. Slimlytics shows `https://…/api/integrations/revenuecat/{connectionId}/webhook`.
2. In RevenueCat, open **Project settings → Integrations → Webhooks → Add new configuration**, paste that URL, and send all events (Slimlytics uses `INITIAL_PURCHASE`, `RENEWAL`, `NON_RENEWING_PURCHASE` and `CANCELLATION`, and acknowledges the rest).
3. Generate a random **authorization header value** of 32–256 printable characters (for example `openssl rand -hex 32`), enter it in RevenueCat's **Authorization header value** and paste the same value into Slimlytics. A `Bearer ` prefix is optional on either side. Every webhook is refused until you do. RevenueCat API keys (`sk_`, `atk_`, `appl_`, `goog_`, `amzn_`, `strp_`, `rcb_`) are rejected.
4. Make a sandbox purchase (or **Send test event**, which is acknowledged as `ignored`). The panel shows the last webhook's event, time and outcome and any refunds waiting for their sale.

`event.environment` must match the connection (`SANDBOX` for a sandbox connection, `PRODUCTION` for live); anything else is `ignored`. Sandbox sales use `test:` keys and are excluded from reports. To go live, disconnect and connect again with **Live mode** checked (a second RevenueCat webhook for production is the simplest setup). **Disconnect** deletes the connection, the encrypted value and RevenueCat's held refunds; the URL then returns `404` and recorded revenue is kept.

```text
GET    /api/sites/{siteId}/integrations/revenuecat
PUT    /api/sites/{siteId}/integrations/revenuecat   {"liveMode": false}                                → issues webhookPath
PUT    /api/sites/{siteId}/integrations/revenuecat   {"authorizationHeader": "…", "liveMode": false}
DELETE /api/sites/{siteId}/integrations/revenuecat
POST   /api/integrations/revenuecat/{connectionId}/webhook    (Authorization required)
```

### How webhooks map

| RevenueCat event | Recorded as |
| --- | --- |
| `INITIAL_PURCHASE` with positive `price_in_purchased_currency` | Conversion `subscription_start`, key `revenuecat:transaction:{transaction_id}`, time `purchased_at_ms` |
| `RENEWAL` | Conversion `subscription_payment`, same key scheme |
| `NON_RENEWING_PURCHASE` | Conversion `purchase`, same key scheme |
| `CANCELLATION` with `cancel_reason=CUSTOMER_SUPPORT` and negative price | Full refund of that transaction, key `…:{transaction_id}:refund`, time `event_timestamp_ms` |
| Free trials (zero price), other cancellations, `PRODUCT_CHANGE`, `EXPIRATION`, `TEST`, wrong environment, missing transaction/currency/price, transaction IDs ending in `:refund`, or no usable timestamp (sales fall back to `event_timestamp_ms`) | Ignored with `200` |

Family Sharing grants and revocations (`is_family_share: true`) are ignored even if they include a price. Only the paying purchaser's transaction counts.

Amounts are `price_in_purchased_currency` in the purchased `currency`; the USD estimate `price` is not used and currencies are never converted. Store prices include any tax or store fee RevenueCat reports in that field. `original_app_user_id` (or `app_user_id`) is stored only as the site-keyed HMAC.

### Delivery, retries and ordering

- **Authenticity.** RevenueCat does not sign bodies; it sends your chosen value in the `Authorization` header. Slimlytics compares it in constant time against the encrypted stored value. Missing or wrong values get `400`; unknown or disconnected endpoints get `404`.
- **Tenant isolation, retries, out-of-order refunds and permanent failures** behave as for Stripe: each site has its own URL and value; a refund before its purchase is held (`deferred`) and applied when the sale arrives; redeliveries are `duplicate`; rule violations return `200` with `status: "rejected"`, database failures `5xx` so RevenueCat retries.

### Attribution

Sales are `unknown` unless attribution is enabled and the app sets subscriber attributes `slimlytics_client_ip` and `slimlytics_user_agent` (for example via `Purchases.setAttributes` or the REST attributes endpoint from your own backend, using the IP and User-Agent of the web request that led to the install or purchase). They arrive as `event.subscriber_attributes`. Purchases made purely inside a native app usually have no matching web visit and stay `unknown`. The same consent caveats as Stripe metadata apply.

### Limits

- The authorization value is a shared bearer secret, not a body signature, and RevenueCat signs no timestamp; anyone holding it could post forged events. Keep it random and rotate it by pasting a new value (the URL stays the same). Replays of real events only produce `duplicate`.
- RevenueCat reports refunds only as full refunds of a transaction; partial refunds are not represented.
- `REFUND_REVERSED` is ignored, so a reversed refund stays counted as a refund.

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
cargo test --manifest-path backend/Cargo.toml --lib stripe_revenue
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test stripe_revenue -- --include-ignored
cargo test --manifest-path backend/Cargo.toml --lib paddle_revenue
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test paddle_revenue -- --include-ignored
cd frontend && npm test -- tests/revenue-attribution.test.ts tests/stripe-revenue.test.ts tests/paddle-revenue.test.ts
```
