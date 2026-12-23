# Migrating from Google Analytics 4

The public assistant at `/tools/ga4-migration` walks a customer through a GA4 → Slimlytics
switch. It runs entirely in the browser: pasted event lists and CSV exports are never uploaded,
and results show column names, counts and valid event names. Use anonymized samples only.

Code: `frontend/src/lib/ga4-migration.ts` (mapping and validation),
`frontend/src/lib/components/marketing/Ga4MigrationAssistant.svelte` (UI).

## Steps

1. **Map events.** Paste GA4 event names. Each one is classified as:
   - *Automatic* — `page_view` (and `view_search_results`) become pageviews.
   - *Opt-in automatic* — `click` (outbound), `file_download`, `form_submit`, `scroll`,
     `video_*` map to [automatic events](AUTO_EVENTS.md) enabled with `data-auto-events`.
   - *Custom* — anything else becomes `Slimlytics.event('name')`. `purchase` adds numeric
     `revenue` and `currency`.
   - *Computed for you* — `session_start`, `first_visit`, `user_engagement` need no event.
   - *Not supported* — `form_start` (would observe typing) and app `screen_view`.
   Use letters, digits and underscores, starting with a letter (120 UTF-16 units maximum).
   The planner previews the first 200 distinct names. Video actions share one event and goal.
2. **Install.** A direct-install snippet with a `YOUR_WRITE_KEY` placeholder and the needed
   `data-auto-events` keys. Install it next to GA4. Put the separate custom event examples
   in the appropriate handlers after tracker load, never in the install tag.
3. **Goals.** GA4 key events become goals (`name`, `eventName`); add a `pathPattern` if needed.
4. **Campaign tags.** `utm_source|medium|campaign|term|content` are collected; Campaigns groups by campaign name.
   `utm_id`, `utm_source_platform`, `utm_creative_format`, `utm_marketing_tactic` and ad-click IDs
   (`gclid`, `fbclid`, …) are shown as not reported.
5. **Check an export.** Choose or paste a CSV exported from a GA4 report or exploration
   (Share → Download file → CSV). The checker:
   - skips GA4 `#` comment lines and blank lines, handles quoted values and a UTF‑8 BOM;
   - marks every column as *mapped* (with its Slimlytics report), *unsupported*, or
     *identifier* (`User ID`, `user_pseudo_id`, `client_id`, email, IP …, never imported);
   - counts rejected records and lists the first 50 with line numbers (bad quotes, width,
     missing event names or invalid non-negative integer counts). An unclosed quote can
     consume the rest of a file. Split samples over 50,000 records, 256 columns or 250,000 cells;
   - checks decoded query keys (`token`, `%65mail`, …) across all columns in accepted rows,
     including unsupported dimensions, and counts each flagged cell once
     without displaying values. This warning is not a guarantee of tracker redaction;
   - totals events by name (using *Event count* when present, otherwise rows) and shows
     the top 200 with an explicit omission count. Use a single UTF-8 report per file.
   Files over 5 MB, binary files, empty files, header-only files and files with no recognised
   GA4 column are rejected with a message.
6. **Dual run.** A checklist for running both tools for at least 14 days.
7. **Expected differences.** Users vs visitors, sessions, views, engagement vs bounce rate,
   conversions vs goals, attribution and geography.

The assistant does not import historical GA4 data or change any site settings.

## Tests

```sh
cd frontend && npm test -- --run tests/ga4-migration.test.ts
```

Covers event, UTM and metric mapping; CSV parsing; mapped/unsupported/identifier columns;
rejected rows with line numbers; that random runtime-generated secrets and emails in an export
never appear in the report; size, binary, empty and non-GA4 failures; and the UI (event table,
install snippet, goal suggestions, export check, alerts, checklist progress, footer link).
