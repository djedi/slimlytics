# Shareable milestone images and PDF reports

On a site's **Overview**, choose **Create shareable image or PDF** to turn the current
date range's stats into a 1200×630 social image or a printable A4 report.

![Example Shop: 4,200 visitors, 12,345 page views and 5,000 sessions, November 1–28, 2026](milestone-example.svg)

## Options

- **Stats to include**: visitors, page views, sessions, bounce rate, visit duration (at least one).
- **Headline**: free text, truncated to 80 characters and wrapped to two lines in the image.
- **Redaction**: site name is shown by default; the domain is hidden by default. With both
  off the report says "A website".
- **Branding** (optional, ≤ 40 characters) and **“Made with Slimlytics”** attribution.
- **Client branding** (when the site is in a branded portfolio): replaces the free-text branding with
  the client's name, logo, color and footer, and limits stats to its template. See [WHITE_LABEL.md](WHITE_LABEL.md).
- **Link** (optional): only `http`/`https`; credentials, query strings and fragments are
  removed because they often carry tokens. Links longer than 80 characters after cleanup
  are omitted. Check paths, names and custom text for private information before export.

Every report shows the loaded date range and traffic selection (People, People + suspected bots,
or All traffic including bots), a cookieless-estimate note, and a
small-sample warning below 100 visitors.

## Export

- **Download SVG / PNG**: rendered locally (PNG via a canvas). The SVG has `role="img"`,
  a `<title>` and a `<desc>` listing every value, and uses high-contrast text.
- **Print / save as PDF**: opens the browser print dialog for a self-contained document
  with the image, a stats table and caveats; choose “Save as PDF”.

## Privacy

Generation is entirely client-side: no uploads, nothing is ever published automatically, and the
only API call loads the client branding you choose. Site IDs and write/server/proxy keys are never copied into the report
model. All text is XML/HTML-escaped. For links others can open, use [Sharing](SHARING.md).

Tests: `frontend/tests/milestone-report.test.ts`.
