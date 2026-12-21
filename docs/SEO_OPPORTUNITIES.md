# SEO quick wins and content decay

The **Search Console** and **Bing** views of a site show an *Opportunities* panel built from the
search data Slimlytics has already synced. Nothing new is fetched from Google or Bing, and the two
engines are analysed separately (their positions, CTRs and date buckets are not comparable).

API: `GET /api/sites/{id}/reports/seo-opportunities?from=YYYY-MM-DD&to=YYYY-MM-DD` (any site
member; up to a 367-day period). The logic lives in `seo_opportunities` in
`backend/src/search_console.rs`.

## Periods and coverage

- **Matched periods.** `from..=to` is compared with the same number of days immediately before it
  (`previousFrom..=previousTo`).
- **Coverage.** For each engine and period, `coveredDays` of `days` had synced data — Search
  Console: days with any cached row; Bing: days with a cached daily site total.
- **Per-day rates.** Comparisons use clicks or impressions per covered day, so a sync gap is never
  read as a drop.
- **Comparisons need coverage.** Rising queries, decay and inactive pages are only evaluated when
  both periods have at least `minCoverage` (80%) of their days synced. Otherwise the check reports
  `evaluated: false, reason: "insufficientCoverage"` and the UI says so instead of “nothing found”.
  Other reasons: `notConnected`, `noData`, `missingDimension` (no relevant rows in one or both periods).
  Site totals alone do not establish query or page coverage. Missing baselines yield null growth and
  null `increasePerDay`; these queries sort after measured gains. Quick wins require 100 ranked impressions.
  Pages are grouped without query strings or fragments; non-HTTP(S) and credential-bearing URLs are excluded.
- **Missing is not zero.** A query or page with no row in a period is returned as `null` and shown
  as “Not reported” / “None reported”. Google omits rare (anonymised) queries, so absence only means
  the engine did not report it.

## Rules and sample floors

All thresholds are returned as `thresholds` with every response.

| Finding | Rule |
| --- | --- |
| Quick win | Query with ≥ 100 impressions in the period, impression-weighted position 4–15, and CTR below the typical CTR for that position (benchmark curve in `expected_ctr`). `potentialClicks` = impressions × CTR gap. Bing rows without a ranked position are skipped. |
| Rising query | Query with ≥ 100 impressions now and impressions per covered day up ≥ 50% on the previous period, or not reported at all before (`growth: null`, `previouslyReported: false`). |
| Sustained decay | Page with ≥ 20 clicks in the previous period whose clicks per covered day fell ≥ 30% overall **and** in each half of the current period (a one-off dip that recovers is not decay). |
| Inactive page | Page with ≥ 50 impressions in the previous period and no row at all in a well-covered current period. |

Each list is ranked (potential clicks, impression gain per day, clicks lost per day, previous
impressions) and capped at 25.

## Limitations

- Search Console rows are synced with query, page, country and device dimensions; page totals
  therefore exclude anonymised queries and may undercount.
- Bing query and page rows come in roughly weekly buckets dated by their start day; a bucket counts
  toward the period its start date falls in, so half-period splits on Bing are coarse.
- The expected-CTR curve is a generic benchmark, used for ranking, not a forecast.
- Comparisons need history: the scheduled sync keeps a rolling 28 days, so a newly connected site
  shows comparisons as withheld until the previous period has accumulated or been synced.
