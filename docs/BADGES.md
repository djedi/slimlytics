# Embeddable traffic milestone badges

A **traffic badge** is a small public SVG image for a README, footer or press page, such as
"visitors · 30 days | 10K+". Badges are a kind of [share link](SHARING.md) (#147). They use the
same owner/admin permissions, the 50-link quota, one-time tokens, expiry and immediate revocation (#160).

![visitors · 30 days: 10K+ visitors. Privacy-first stats by Slimlytics](badge-example.svg)

## Creating a badge

Open a site → **Settings** → **Read-only dashboards and embeds** and choose the **Traffic badge** link type:

- **Badge total**: visitors, page views *or* sessions (exactly one).
- **Date range**: the trailing 7–365 days, ending today in the site's timezone.
- **Name** (optional): printed on the badge. If you leave it empty, it's generated, e.g. `page views · 30 days`.
- **Precision**:
  - **Milestone only** (default) shows the highest threshold reached: 100, 250, 500, 1K, 2.5K, 5K, 10K, … Below 100 it shows `under 100`.
  - **Exact total** (e.g. `12,345`) must be chosen explicitly.
- **Expires** (optional).
- **Attribution** (on by default): adds a "Slimlytics" segment to the badge. The embed code also links the badge to your Slimlytics instance.

Badges cannot have a password, because `<img>` cannot send one. The API rejects passwords on badges, and the database enforces it with a constraint.

After creation you see a live preview plus copyable **HTML** and **Markdown** code. The token is shown only once:

```html
<a href="https://YOUR-SLIMLYTICS/" rel="noopener"><img src="https://YOUR-SLIMLYTICS/api/shared/TOKEN/badge.svg"
  alt="visitors · 30 days traffic milestone badge" height="20" loading="lazy" referrerpolicy="no-referrer"></a>
```

```markdown
[![visitors · 30 days traffic milestone badge](https://YOUR-SLIMLYTICS/api/shared/TOKEN/badge.svg)](https://YOUR-SLIMLYTICS/)
```

## Privacy

- A badge contains only its name, its value and the optional attribution. The site name, domain, site ID, keys, pages, referrers and any other data never appear in it.
- Milestone badges never reveal the precise total.
- A badge token serves **only** the image. `GET /api/shared/{token}` returns `404` for badge tokens, so the token can't be used to read the JSON dashboard.
- Totals come from the same human-traffic overview query as the dashboard, and they respect the site's path exclusions.
- Anyone who can see the embedding page can read the token, so treat badges as public. Check the name you print on the badge.

## Accessibility

The SVG has `role="img"`, plus an `aria-label` and a `<title>` that read as a full sentence, e.g. "visitors · 30 days: 10K+ visitors. Privacy-first stats by Slimlytics". The text segments are hidden from assistive technology. The text is white on dark slate and green backgrounds, which gives a contrast ratio of at least 4.5:1. The suggested embed code includes meaningful `alt` text.

## Caching and revocation

- The total is cached in memory for 60 seconds per link revision, the same as other share payloads. Editing the link takes effect on the next request.
- Responses carry `Cache-Control: no-cache, max-age=0` and an `ETag`. Browsers and proxies may keep the image, but they must revalidate it on every use. An unchanged badge answers `304 Not Modified` cheaply.
- Every request, including conditional ones, resolves the token against the database. A **revoked or expired** badge therefore returns `404` on the very next load, even when the client holds a valid ETag. Image proxies that ignore `no-cache` (some README renderers) may show a stale copy until their own cache expires.
- Other headers: `Content-Type: image/svg+xml`, `X-Content-Type-Options: nosniff`, a sandboxing `Content-Security-Policy`, `Cross-Origin-Resource-Policy: cross-origin` (so other sites can embed the image), `Referrer-Policy: no-referrer` and `X-Robots-Tag: noindex`.
- Anonymous loads are limited to 120 per minute per source IP per badge.

## API

| Method | Path | Notes |
| --- | --- | --- |
| `POST` | `/api/sites/{id}/shares` | `{kind:"badge", metrics:["visitors"\|"pageViews"\|"sessions"], rangeDays, label?, precision?: "milestone"\|"exact", expiresAt?, attribution?}` → `201` with `token` once and `precision`. |
| `PATCH` | `/api/sites/{id}/shares/{shareId}` | Also accepts `precision` for badges. Sending `precision` for other kinds, or a password for a badge, returns `400`. |
| `POST` | `/api/sites/{id}/shares/{shareId}/revoke` | Immediate and permanent. |
| `GET` | `/api/shared/{token}/badge.svg` | Anonymous. `404` for unknown, revoked, expired or non-badge tokens. Supports `If-None-Match`. |

## Tests

```sh
cargo test --manifest-path backend/Cargo.toml --lib badges::        # thresholds, precision, SVG
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml --test shares -- --include-ignored
cd frontend && npm test -- --run tests/shares.test.ts
```
