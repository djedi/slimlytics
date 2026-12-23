# Return cohorts

**Insights → Same-day return cohorts** answers one question: of the people who arrived on a day,
how many came back later that same day?

It does not answer whether people come back tomorrow, next week or next month. Slimlytics derives
visitor identifiers from a hash that includes the UTC date, so every visitor gets a new, unrelated
identifier at UTC midnight. Those rates are always shown as **Unavailable**. This report adds no
cookie, browser storage, longer-lived identifier or stored profile.

## Definitions

| Term | Meaning |
| --- | --- |
| Cohort | A UTC day, whatever the site's timezone, because that is how long an identifier lasts |
| Entry | A visitor's first page view of the UTC day |
| Return | A later page view after at least **30 minutes** without any event from that visitor. Continuous browsing is one visit; custom events keep a visit alive but are neither entries nor returns |
| Windows | 30 min – 2 h, 2 – 6 h and 6 – 12 h after entry. The start is included and the end is not |
| Eligible | Visitors whose whole window ended by UTC midnight. Someone who arrived at 21:00 UTC is eligible for 30 min – 2 h only |
| Rate | Eligible visitors who returned in the window ÷ eligible visitors |

Windows are independent, not cumulative: someone who returns twice can count in two of them, and
the denominators differ, so do not add or subtract rates across columns.

## Statuses

| Status | When | Values |
| --- | --- | --- |
| `available` | The day is complete with at least 20 eligible visitors | All shown; a `0` is a real zero |
| `insufficient` | The day is complete with fewer than 20 eligible visitors | `returned` and `rate` are null |
| `incomplete` | The UTC day has not ended | Only visitors so far |
| `unavailable` | Data retention no longer covers the whole day (`retention`), or the question spans days (`identifier-rotation`) | All null |

`summary` pools the counts of every complete day, including small ones, and applies the same
20-visitor floor. The floor keeps noisy rates out of the report. It is not an anonymity guarantee.

## Consent, privacy signals, deletion and retention

- **Consent and opt-outs**: visits that were never collected (no consent, Do Not Track, opted-out
  browsers) are absent. After consent is revoked no later return can be seen; events already
  collected still count until deleted.
- **Global Privacy Control**: any GPC event removes that visitor's whole day from the report.
- **Excluded**: bots, internal traffic, excluded paths and server-ingested events. A site that only
  uses server ingestion therefore has no cohorts.
- **Deletion**: the report is computed from stored events on each request and nothing is cached or
  rolled up. Deleted events leave both sides of the rate immediately.
- **Retention**: a partly expired day is withheld, since losing a first visit would make a return
  look like an entry. Sites that keep one day of data never have a complete cohort. Raising the
  retention setting does not bring earlier days back.

## API

`GET /api/sites/{siteId}/retention-cohorts?from=YYYY-MM-DD&to=YYYY-MM-DD`

Any site member can read it, including viewers; API tokens need `analytics:read`. `from` and `to`
are UTC days, at most 367 of them. The response holds aggregates only, never visitor identifiers.

```json
{
  "timezone": "UTC", "minEligible": 20, "inactivityMinutes": 30,
  "cohorts": [{
    "date": "2026-07-01", "status": "complete", "reason": null, "visitors": 33,
    "intervals": [
      {"key": "30m-2h", "status": "available", "eligible": 32, "returned": 7, "rate": 0.2188}
    ]
  }],
  "longTerm": [{"key": "next-day", "status": "unavailable", "reason": "identifier-rotation"}]
}
```

## Limits

- Identifiers also depend on IP address and browser. A phone that moves from Wi-Fi to mobile data
  counts as a second visitor, which lowers rates. People sharing an address and browser version
  merge into one, which raises them.
- UTC midnight falls during the working day in some regions. Sites there have fewer eligible
  visitors in the longer windows.
- Late events and automated-traffic detection can still change a recently completed day slightly.
- The dashboard sends the dates of the selected range as UTC days, so near midnight the newest UTC
  day may be missing or may just have started.

## Tests

```sh
TEST_DATABASE_URL=postgres://… cargo test --manifest-path backend/Cargo.toml \
  --test retention_cohorts -- --include-ignored --test-threads=1
npm --prefix frontend test -- --run tests/retention-cohorts.test.ts
```

Use a disposable database. Fixtures are synthetic and credentials are generated on each run.
