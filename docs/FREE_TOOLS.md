# Free public tools

No-account tools on the marketing site. All are listed in the footer, `static/sitemap.xml`
and `src/lib/canonical.ts`. The tracker detector is documented in [Tracking health](TRACKING_HEALTH.md#free-tracker-detector-public).

## UTM builder (`/tools/utm-builder`)

Builds a campaign link from a destination plus `utm_source`, `utm_medium`, `utm_campaign`
(required) and `utm_term`, `utm_content` (optional). The builder runs only in the browser and
makes no network requests.

* **Encoding.** Values go through `URLSearchParams`, so spaces, `&`, `/` and non-ASCII text are
  encoded correctly. Fragments (`#faq`) stay after the query string.
* **Validation.** Only `http`/`https` addresses are accepted. Bare domains get `https://`.
  `javascript:`, `data:`, addresses with a username or password, empty values and values over
  200 characters are rejected with a message next to the field (`aria-invalid` and
  `aria-describedby`). The copy button stays disabled until the link is valid.
* **Safe query handling.** Existing non-UTM parameters are kept. Existing `utm_*` parameters
  are replaced, with a warning. Sensitive parameters are removed before preview or copy,
  with a warning: `token`, `access_token`, `auth`, `authorization`, `password`, `passwd`,
  `secret`, `api_key`, `email`, `phone`, `session`, `code` and `signature`, plus common
  variants such as `refresh_token` and `client_secret`. Fragments containing `=` are rejected.
  Use public URLs only: custom keys, paths and campaign labels could still contain private data.
* **Copy/reset.** Copy URL writes to the clipboard on request. If denied, select the preview
  and copy manually. Reset clears every field. Share the tool by its path, not form values.
* **Onboarding.** Links to `/register`, `/docs#tracking-setup` and the comparison page.

Logic: `frontend/src/lib/utm-builder.ts`. UI: `frontend/src/lib/components/marketing/UtmBuilder.svelte`.

## Privacy analytics comparison (`/tools/privacy-analytics-comparison`)

A table comparing Slimlytics, Plausible CE and Matomo On-Premise on three criteria: cookieless by default, open-source license, and officially
self-hostable. Each criterion's definition is shown on the page. Every cell has a verdict, a
short note and a link to the vendor page it is based on.

Data lives in `frontend/src/lib/privacy-comparison.ts`. To update it:

1. Re-check every source link and correct any cell whose source no longer supports it.
2. Set `checkedOn` to the date of the check. The page shows this date in a `<time>` element.
   It warns readers once the data is more than 180 days old (`STALE_AFTER_DAYS`).
3. Add only facts a reader can confirm at the linked page. Leave out prices, plan limits and
   performance claims.

On narrow screens the table becomes a stack of labelled cards. On wider screens it scrolls
horizontally inside a focusable region.

## Tests

`frontend/tests/utm-builder.test.ts` covers:

* encoding and preserved parameters
* stripping secrets (the fixture secrets are random values generated at runtime)
* rejecting unsafe schemes and login URLs
* preventing form values from entering navigation links
* copy, reset and clipboard failure
* accessible errors
* onboarding links
* the comparison's dates, sources and criteria
* footer links

Run it with:

```sh
cd frontend && npm test -- --run tests/utm-builder.test.ts
```
