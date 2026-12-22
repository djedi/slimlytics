# Core Web Vitals

The tracker (1.4.0+) can measure real-user Core Web Vitals: **LCP** (Largest Contentful Paint),
**INP** (Interaction to Next Paint) and **CLS** (Cumulative Layout Shift). Collection is **off** by
default and sampled, and it follows the same consent and privacy rules as every other event.
The dashboard shows p75, coverage, a device breakdown, a page breakdown and a daily trend under
**Insights → Core Web Vitals**.

## Enabling

First-party proxy install (for a direct install also supply `data-write-key` and `data-endpoint`):

```html
<script async src="/your-tracker.js" data-web-vitals="true" data-web-vitals-sample="0.25"></script>
```

- `data-web-vitals="true"` turns collection on. Any other value leaves it off.
- `data-web-vitals-sample` is the share of page loads that measure anything, from `0` to `1`
  (default `1`). Invalid values fall back to `1`. A page load outside the sample creates no
  performance observers at all.

JavaScript:

```js
Slimlytics.init({ writeKey: 'your-site-write-key', webVitals: { sampleRate: 0.25 } });
// or webVitals: true for every page load
```

## What is sent

Each sampled page load sends one `web_vital` event per available metric. It is sent when
the page is first hidden (tab switch, navigation away or close) or on `pagehide`:

| Property | Value |
| --- | --- |
| `metric` | `LCP`, `INP` or `CLS` |
| `value` | LCP and INP in whole milliseconds; CLS unitless, four decimals |

Each measurement has a random `eventId` reused only on retries. The collector uses a site-scoped
hash to count a replay once. The tracker sends no element selectors, attribution details, resource
URLs or timings. The event's page is the landing URL of the document (path only, no query
string), and its device class is the same one used for pageviews. The collector treats
`web_vital` as a reserved name. It drops any other property, along with unknown metrics,
non-numeric values and values outside bounds (LCP/INP 0–600 000 ms, CLS 0–100), so a
modified tracker cannot store extra data.

### How each metric is measured

- **LCP**: the last `largest-contentful-paint` entry before the first key press or pointer
  down or first hide. Even with an async script, the browser's `visibility-state` timeline
  must confirm the document was visible at navigation start. Background loads and browsers
  without that history omit LCP; INP and CLS remain independently eligible.
- **INP**: group `event` entries (16 ms threshold) and `first-input` by `interactionId` and
  skip one slowest interaction per 50 document interactions (≈ p98). We use the browser's
  `performance.interactionCount` and omit INP when unavailable, since fast interactions can be invisible.
  INP is omitted if there was no interaction or the requested rank wasn't captured.
- **CLS**: the largest session window of layout shifts not caused by recent input (shifts < 1 s
  apart, window ≤ 5 s). It is reported as `0` when the browser supports layout-shift but nothing
  moved.

### Lifecycle and overhead

- Up to four passive `PerformanceObserver`s are created (buffered, so the tracker may load
  late), plus two passive input listeners and a `visibilitychange` / `pagehide` hook. They are
  disconnected after the report and on `destroy()`.
- Each document reports once. SPA route changes do not create new reports because browsers do
  not emit LCP for soft navigations. Metrics use the landing URL and initial pageview time
  (tracker initialization time for manual tracking), even across midnight. Delivery starts
  immediately at first hide without waiting for a pending pageview request.
- Only the 500 slowest interaction candidates are retained, including late interactions.

## Privacy and consent

- Off unless enabled, and sampled before observing.
- Consent must be granted at initialization and remain granted through reporting. Denial or
  revocation skips this document, even after a later grant, to avoid replaying buffered entries.
  The next consenting page load is eligible for sampling.
- Never sent when Global Privacy Control is on (GPC strips event properties, so vitals would be
  empty), when Do Not Track is respected, for opted-out browsers (`#slimlytics-ignore`) or for
  documents marked `data-slimlytics-ignore` on `<body>`.

## Browser support

The tracker checks `PerformanceObserver.supportedEntryTypes` and observes only what the browser
supports, so unsupported browsers degrade quietly:

| Browser | LCP | INP | CLS |
| --- | --- | --- | --- |
| Chromium (Chrome, Edge, Opera) | ✓ | ✓ | ✓ |
| Firefox | Requires LCP and visibility history | Requires interactionCount and Event Timing | — |
| Safari | Requires LCP and visibility history | Requires interactionCount and Event Timing | — |
| No `PerformanceObserver` | — | — | — |

Coverage in the dashboard is therefore lower than your sample rate on sites with many Safari
or Firefox visitors.

## Reading the report

`GET /api/sites/{siteId}/web-vitals?from=YYYY-MM-DD&to=YYYY-MM-DD` (any site member, including
viewers; API tokens need `analytics:read`). Optional `device=desktop|mobile|tablet|unknown` and `path=/some/page` narrow every
section, so `trend` becomes that device's or page's daily trend. In the dashboard, use the
**Device** selector or click a page.

- **p75** is the 75th percentile (`percentile_cont`) of human-traffic samples. Ratings use
  Google's thresholds: LCP ≤ 2.5 s good, > 4 s poor; INP ≤ 200 ms good, > 500 ms poor; CLS ≤ 0.1
  good, > 0.25 poor. Ratings use the unrounded percentile, before display rounding.
- **Insufficient samples**: with fewer than **20** samples for a metric (overall, per device,
  per page or per day), `p75` and `rating` are `null` and `sufficient` is `false`. The dashboard
  shows "Not enough samples (n of 20 needed)" or `—`.
- **Coverage** is page loads with vitals divided by page views. It is estimated from the
  most-sampled metric, so it reflects sample rate × consent × browser support.
- Pages are the top 25 by samples. The trend has one row per day in the site's timezone.

`web_vital` events also count as custom events in the overview's event total and appear in
the events list, like other automatic events.
