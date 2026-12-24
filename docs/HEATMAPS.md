# Aggregate heatmaps

![Insights heatmap with synthetic sample data](heatmap-light.png)

Heatmaps show where a sample of page views was clicked and how far down it was seen, on public
pages you choose. They are **off** by default. They are counts, not session recordings:
Slimlytics never captures the DOM, screenshots, text, pointer movement, keystrokes, timing or the
order of clicks, and nothing can be replayed.

## Turning them on

Deploy the migration and backend before the new tracker. The script list controls what the browser
sends; the dashboard list independently controls what the collector accepts and keeps.

1. An owner or admin lists the pages under **Settings → Heatmaps**, one exact path per line (at most 20).
2. Add the same pages to the tracker's script tag:

```html
<script async src="/your-tracker.js" data-heatmap-pages="/,/pricing" data-heatmap-sample="0.1"></script>
```

`data-heatmap-sample` is the share of page views that record anything, from `0` to `1`. It
defaults to `0.1`, also when the value is invalid. In JavaScript:

```js
Slimlytics.init({ writeKey: 'your-site-write-key', heatmap: { pages: ['/', '/pricing'], sampleRate: 0.1 } });
```

Only list pages that anyone can open without signing in. Slimlytics cannot tell whether a page is
public; that is your declaration.

### Pages that are refused

The tracker and the collector both apply these rules:

- Wildcards, queries and fragments: a heatmap belongs to one exact path. A trailing slash is ignored.
- Paths with a segment such as `login`, `account`, `admin`, `app`, `dashboard`, `checkout`, `cart`,
  `billing`, `orders`, `users`, `settings` or `messages`, or containing `reset`, `password`,
  `token`, `invite`, `verify`, `auth`, `secret` or `magic`.
- Paths with a run of six digits or a long hexadecimal ID, segments over 32 characters, or
  characters other than letters, digits, `.`, `_` and `-`.
- Pages in the site's excluded paths, and hosts other than the site's domain (with or without `www.`).

## What is sent and stored

Each sampled page view sends one report when the page is first hidden or left:

| Field | Value |
| --- | --- |
| `url` | Origin and path |
| `viewport` | `mobile` (< 768 px), `tablet` (768–1023), `desktop` (1024–1599) or `wide` (≥ 1600), by window width |
| `clicks` | Up to 40 distinct grid cells, sorted |
| `depth` | Deepest of 20 page rows that was seen |

The grid is 10 columns by 20 rows: a cell is 10% of the page's width by 5% of its height. The
report has no event ID, time, title, referrer or screen size. The collector adds it to daily
counters (`heatmap_bins`: site, day, path, viewport, kind, bin, views) and discards it. There is no
event row, live-stream entry or visitor identifier, and reports do not count toward goals, exports or
page-view limits. Malformed bins or extra fields in `properties` are refused with `400`.

As with any request, the collector sees the sender's IP address and user agent. It uses them only
for rate limiting and to drop bot traffic, and does not store them with heatmap data.

### Never recorded

- Clicks on or inside form fields, labels, forms, editable content, embedded frames and anything marked
  `data-slimlytics-ignore`. Add that attribute to any other element you want left out.
- Keyboard activations and right clicks.
- **The whole page view** if a password, payment-card or one-time-code field is detected,
  including inside nested open shadow roots. Detection at startup or before a scroll measurement
  discards the visit even if the field disappears before navigation. Custom elements without an accessible shadow
  root also suppress the sample. Browsers do not expose closed roots on ordinary elements;
  never enable a page with private embedded content, even if it is normally hidden.

## Alignment

Positions are relative to the whole page, so the same element falls in the same cell whether or
not the page is scrolled. Each viewport class has its own grid because layouts differ.
Changing viewport class or entering a hash route (`#/` or `#!/`) discards the sample.

- Clicks in `position: fixed` elements are placed where the element sits on the unscrolled page.
- Clicks in `position: sticky` elements are left out once the page is scrolled, since their original
  position is unknown.
- Pages that scroll inside an inner container, grow while scrolling, or center fixed-width content
  in very different window widths align less precisely.

## Reading the report

**Insights → Heatmaps** (any site member), or:

`GET /api/sites/{siteId}/heatmaps?from=YYYY-MM-DD&to=YYYY-MM-DD[&path=/pricing][&viewport=mobile]`
(API tokens need `analytics:read`).

- A cell counts at most once per page view, so repeated clicking does not inflate it.
- Below **20** sampled views for a page and viewport, nothing is shown, not even the count.
- Cells and rows below **5** views are withheld. `null` means withheld, never zero.
- Other counts are rounded down to a multiple of 5. This reduces precision, but overlapping
  reports can still reveal that a threshold was crossed.

Counts are page views, not people: one person who reloads a page can be counted more than once.

## Opting out

**Visitors.** Heatmaps always honor Do Not Track, even when other analytics use `respectDnt: false`.
Nothing is recorded with Do Not Track,
Global Privacy Control, `#slimlytics-ignore`, or without consent. Opting out also discards what the
current page view had recorded but not sent. After consent is revoked, recording resumes only on the
next page. Because stored counts are not linked to anyone, past contributions cannot be found or removed
individually.

**Site owners.** Remove a page from the list, or choose **Turn off and delete data**. Collection
stops immediately, whatever the tracker still sends, and the counters are deleted.
Remove the tracker attribute too to stop browser requests. The collector also drops requests
carrying GPC or `DNT: 1`. Only an absent DNT header or `DNT: 0` passes the DNT check.

![Heatmap settings on a synthetic site](heatmap-settings.png)
API: `PUT /api/sites/{siteId}/heatmap-pages` with `{"paths": []}` (owners and admins; `sites:write`).

## Retention

Daily counters are deleted after **90 days**, or after the site's own retention if it is shorter.
An hourly job deletes them, and reports leave expired days out even before it runs.

## Tests

```sh
(cd tracker && npm test -- --run tests/heatmap.test.ts)
(cd frontend && npm test -- --run tests/heatmap.test.ts)
# Requires a disposable PostgreSQL database in TEST_DATABASE_URL:
cargo test --manifest-path backend/Cargo.toml --test heatmaps -- --include-ignored
# Alignment and UI in a real browser; no backend needed. Writes screenshots to test-results/heatmap.
(cd tracker && npm run build) && (cd frontend && npm run build)
(cd frontend/e2e && npm test -- --config heatmap.config.ts --project=chrome)
```

`tracker/tests/fixtures/heatmap.json` holds the synthetic alignment and page-eligibility cases that
the tracker and backend tests share.
