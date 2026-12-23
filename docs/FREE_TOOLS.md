# Free public tools

No-account tools on the marketing site. All are listed in the footer, `static/sitemap.xml`
and `src/lib/canonical.ts`. The tracker detector is documented in [Tracking health](TRACKING_HEALTH.md#free-tracker-detector-public).

The GA4 migration assistant (`/tools/ga4-migration`) is documented in [GA4_MIGRATION.md](GA4_MIGRATION.md).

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

## AI crawler policy checker (`/tools/ai-crawler-checker`)

Paste a robots.txt and, optionally, a path or full URL (default `/`). The checker shows whether
the file allows or blocks each major AI agent for that path. It runs entirely in the browser:
it does not fetch the site's robots.txt or send the pasted text anywhere.

* **Agents.** GPTBot, OAI-SearchBot, ChatGPT-User, ClaudeBot, Claude-SearchBot, Claude-User,
  Google-Extended, Applebot-Extended, PerplexityBot, Perplexity-User, CCBot and
  meta-externalagent. Each row links to the vendor's own documentation and is labelled as model
  training, AI search or user-requested fetch. Keep `AI_AGENTS` in `src/lib/ai-crawler-policy.ts`
  in line with those pages.
* **Precedence (RFC 9309).** User-agent tokens match case-insensitively and exactly (`Claude`
  does not match `ClaudeBot`). Repeated groups for the same agent are merged. With no named group
  the agent uses `User-agent: *`, and with neither everything is allowed. Within a group, the
  longest matching pattern wins and `Allow` wins ties. An empty `Disallow:` matches nothing.
  The exact `/robots.txt` URI is implicitly allowed even under `Disallow: /` (RFC 9309 §2.2.2).
* **Wildcards.** `*` matches any sequence and a trailing `$` anchors the end. The query string is
  part of the path. Consecutive stars count as one; a final `*` or `*$` adds no specificity.
  Non-ASCII characters and `%xx` escapes are normalized before matching.
  Matching searches literal segments without regex backtracking. Paths and URLs are limited to 8192 characters.
* **Malformed input.** Lines without `:`, rules before any `User-agent`, misspelled directives,
  paths not starting with `/` and HTML are flagged (first 20 problems shown with line numbers).
  Files over 500 KiB are rejected.
* **Results.** *Allowed* / *Blocked* follow the file. *Uncertain* means grouping is unclear, the applicable group has
  problem lines, or the agent fetches for a person and its vendor says robots.txt may not apply.
  The page states that robots.txt is a request and that allowing an agent does not guarantee
  crawling, citations, ranking or traffic.

Logic: `frontend/src/lib/ai-crawler-policy.ts`. UI: `frontend/src/lib/components/marketing/AiCrawlerChecker.svelte`.
Tests: `cd frontend && npm test -- --run tests/ai-crawler-policy.test.ts`.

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
