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

## Competing pages, weak landings and valuable search landings

API: `GET /api/sites/{id}/reports/search-landings?from=YYYY-MM-DD&to=YYYY-MM-DD` (any site member;
up to a 367-day period; non-members get 404, anonymous callers 401). Shown under the SEO
opportunities panel in the Search Console view (`/app/{site}/search`). Logic: `search_landings`
in `backend/src/search_landings.rs`; SQL: `ORGANIC_LANDINGS_SQL`, `DAILY_CONVERSIONS_SQL`,
`SEARCH_QUERY_PAGES_SQL` and `SEARCH_PAGE_DAILY_CLICKS_SQL` in `backend/src/report_query.rs`.

| Finding | Rule |
| --- | --- |
| Competing pages | Query with ≥ 100 impressions (all pages) where ≥ 2 pages each hold ≥ 10% of its impressions. `primaryPage` is the competitor with the best position. |
| Weak landing match | Query–page pair with ≥ 100 ranked impressions, position ≤ 20, and CTR below 50% of the benchmark CTR for its position. `queryTermsInPath: false` (no query word of 3+ characters in the URL path) is added as a second, informational reason. |
| Valuable landing | Path whose Organic Search landing sessions number ≥ 30 with ≥ 5 converting sessions and a conversion rate above the organic baseline (`baselineConversionRate`, over all organic landing sessions). |
| Correlation | Pearson coefficient over ≥ 14 days with observations for that page, ≥ 20 clicks and ≥ 5 site goal completions on those same days. Missing page days are excluded, reported zeros count, and constant series are suppressed. |

**Estimates are transparent.** Every `estimate` carries `incrementalClicks`, `assumedPosition`,
`assumedCtr` and a plain-language `method`, and `assumptions.ctrCurve` returns the benchmark
curve. Competing: impressions × CTR(best competitor's position) − current clicks (floored at 0).
Weak landing: impressions × (benchmark CTR − current CTR). They rank work; they are not forecasts.

**Attribution vs. correlation.** `valuableLandings` (`attribution: "sameSessionGoalCompletion"`)
counts a conversion only when a human session's first page view in the period came from Organic
Search (the same channel rules as reports), landed on that path, and the same cookieless session
completed a goal afterwards. `correlations` (`kind: "aggregateCorrelation"`) only describe
co-movement across days and are never added to attributed conversions; the UI shows them in a
separate table labelled as such. Daily goals include human traffic from all channels, excluding
bot and internal events before applying the conversion floor.

**Sparse results are suppressed.** The organic baseline also requires 30 sessions and 5 converting
sessions. Search totals per path and individual top queries each require 100 impressions. Query
strings and fragments are removed before grouping competing URLs. Landing pages under the session or conversion floor, and pages
too sparse to correlate, are counted in `suppressed` but never returned, so small numbers cannot
single out visitors. Checks that could not run report `evaluated: false` with `notConnected`,
`noData`, `noOrganicLandings`, `insufficientDays` or `insufficientConversions`.

**Privacy.** Search page URLs pass through the same redaction as tracked URLs, are shown without
query strings or fragments, and credential-bearing or non-HTTP(S) URLs are dropped. Only aggregate
counts leave the database; no visitor or session identifiers are returned.

Limitations: Google only (Bing has no query–page pairs); search clicks per landing path come from
query–page rows and exclude anonymised queries; Search Console dates are Pacific-time days while
conversions use the site timezone, so day-level correlations can be offset by hours; landings
match by path, ignoring host, so multi-host properties merge identical paths.
