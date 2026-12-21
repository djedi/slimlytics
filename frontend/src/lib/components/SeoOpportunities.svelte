<script lang="ts">
  import { ExternalLink, Lightbulb } from '@lucide/svelte';
  import type { SeoCheck, SeoPeriodCoverage, SeoSourceReport } from '#lib/api.ts';
  import { compactNumber } from '#lib/ui.ts';

  let { report }: { report: SeoSourceReport } = $props();

  const engine = $derived(report.source === 'google' ? 'Google Search Console' : 'Bing Webmaster Tools');
  const t = $derived(report.thresholds);
  const percent = (value: number) => `${(value * 100).toFixed(1)}%`;
  const signedPercent = (value: number) => `${value < 0 ? '−' : '+'}${Math.abs(Math.round(value * 100))}%`;
  const position = (value: number | null) => (value === null ? '—' : value.toFixed(1));
  const rate = (value: number) => (value >= 10 ? Math.round(value).toLocaleString() : value.toFixed(1));
  const day = (iso: string) =>
    new Date(`${iso}T00:00:00Z`).toLocaleDateString('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' });
  const range = (period: SeoPeriodCoverage) => `${day(period.from)} – ${day(period.to)}`;
  const pagePath = (url: string) => {
    try {
      const parsed = new URL(url);
      return `${parsed.pathname}${parsed.search}`;
    } catch {
      return url;
    }
  };
  function reason(check: SeoCheck) {
    switch (check.reason) {
      case 'notConnected':
        return `Connect ${engine} to check this.`;
      case 'noData':
        return `No ${engine} data for this check in the selected period.`;
      case 'missingDimension':
        return 'This comparison needs relevant rows in both periods, not just site totals.';
      case 'insufficientCoverage':
        return `Comparing periods needs at least ${Math.round(t.minCoverage * 100)}% of days synced in both periods.`;
      default:
        return 'Not checked.';
    }
  }
</script>

<section class="panel seo-opportunities" aria-label={`${engine} opportunities`}>
  <div class="panel-head">
    <div>
      <p class="eyebrow"><Lightbulb size={13} aria-hidden="true" /> Opportunities</p>
      <h2>SEO quick wins and content decay</h2>
    </div>
  </div>

  {#if !report.connected}
    <div class="empty"><p>Connect {engine} to find quick wins and decaying pages.</p></div>
  {:else}
    <dl class="seo-coverage" aria-label="Coverage">
      <div>
        <dt>This period</dt>
        <dd>
          {range(report.coverage.current)} · {report.coverage.current.coveredDays} of {report.coverage.current.days} days synced
        </dd>
      </div>
      <div>
        <dt>Compared with</dt>
        <dd>
          {range(report.coverage.previous)} · {report.coverage.previous.coveredDays} of {report.coverage.previous.days} days synced
        </dd>
      </div>
    </dl>
    <p class="muted seo-rules">
      Rates are per synced day. Comparisons need {percent(t.minCoverage)} coverage in both periods.
      Quick wins rank {t.minPosition}–{t.maxPosition} with at least {t.minImpressions} impressions with a position
      and a CTR below the benchmark. Rising queries have at least {t.minImpressions} impressions and either appear only now or grow
      impressions by {Math.round(t.risingGrowth * 100)}% or more; decaying pages had at least {t.minPreviousClicks} clicks
      and fell {Math.round(t.decayDrop * 100)}% in both halves of this period; inactive pages had at least
      {t.minPreviousImpressions} impressions before and none reported now. “Not reported” means {engine} sent no row, not zero.
    </p>

    <div class="two-col seo-lists">
      <section>
        <h3>Quick wins</h3>
        {#if !report.checks.quickWins.evaluated}
          <p class="muted">{reason(report.checks.quickWins)}</p>
        {:else if report.quickWins.length}
          <div class="table-wrap">
            <table aria-label="Quick wins">
              <thead>
                <tr>
                  <th scope="col">Query</th>
                  <th scope="col" class="numeric">Pos.</th>
                  <th scope="col" class="numeric">Impr.</th>
                  <th scope="col" class="numeric">CTR / typical</th>
                  <th scope="col" class="numeric">Potential</th>
                </tr>
              </thead>
              <tbody>
                {#each report.quickWins as win (win.query)}
                  <tr>
                    <th scope="row" class="seo-label" title={win.query}>{win.query}</th>
                    <td class="numeric">{position(win.position)}</td>
                    <td class="numeric">{compactNumber(win.impressions)}</td>
                    <td class="numeric muted">{percent(win.ctr)} / {percent(win.expectedCtr)}</td>
                    <td class="numeric"><strong>+{Math.round(win.potentialClicks).toLocaleString()} clicks</strong></td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <p class="muted">No queries in positions {t.minPosition}–{t.maxPosition} with a CTR gap.</p>
        {/if}
      </section>

      <section>
        <h3>Rising queries</h3>
        {#if !report.checks.risingQueries.evaluated}
          <p class="muted">{reason(report.checks.risingQueries)}</p>
        {:else if report.risingQueries.length}
          <div class="table-wrap">
            <table aria-label="Rising queries">
              <thead>
                <tr>
                  <th scope="col">Query</th>
                  <th scope="col" class="numeric">Impr. now</th>
                  <th scope="col" class="numeric">Before</th>
                  <th scope="col" class="numeric">Growth</th>
                  <th scope="col" class="numeric">Pos.</th>
                </tr>
              </thead>
              <tbody>
                {#each report.risingQueries as query (query.query)}
                  <tr>
                    <th scope="row" class="seo-label" title={query.query}>{query.query}</th>
                    <td class="numeric">{compactNumber(query.impressions)}</td>
                    <td class="numeric muted"
                      >{query.previousImpressions === null ? 'Not reported' : compactNumber(query.previousImpressions)}</td
                    >
                    <td class="numeric"><strong>{query.growth === null ? 'Unknown' : signedPercent(query.growth)}</strong></td>
                    <td class="numeric muted">{position(query.position)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <p class="muted">No rising queries met the sample floor.</p>
        {/if}
      </section>

      <section>
        <h3>Sustained decay</h3>
        {#if !report.checks.decayingPages.evaluated}
          <p class="muted">{reason(report.checks.decayingPages)}</p>
        {:else if report.decayingPages.length}
          <div class="table-wrap">
            <table aria-label="Decaying pages">
              <thead>
                <tr>
                  <th scope="col">Page</th>
                  <th scope="col" class="numeric">Clicks/day before</th>
                  <th scope="col" class="numeric">1st half / 2nd half</th>
                  <th scope="col" class="numeric">Change</th>
                </tr>
              </thead>
              <tbody>
                {#each report.decayingPages as page (page.page)}
                  <tr>
                    <th scope="row" class="seo-label">
                      <a href={page.page} target="_blank" rel="noopener noreferrer" title={page.page}
                        >{pagePath(page.page)} <ExternalLink size={11} aria-hidden="true" /></a
                      >
                    </th>
                    <td class="numeric muted">{rate(page.previousClicksPerDay)}</td>
                    <td class="numeric">{rate(page.firstHalfClicksPerDay)} / {rate(page.secondHalfClicksPerDay)}</td>
                    <td class="numeric"><strong>{signedPercent(page.change)}</strong></td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <p class="muted">No pages show sustained decay.</p>
        {/if}
      </section>

      <section>
        <h3>Inactive pages</h3>
        {#if !report.checks.inactivePages.evaluated}
          <p class="muted">{reason(report.checks.inactivePages)}</p>
        {:else if report.inactivePages.length}
          <div class="table-wrap">
            <table aria-label="Inactive pages">
              <thead>
                <tr>
                  <th scope="col">Page</th>
                  <th scope="col" class="numeric">Impr. before</th>
                  <th scope="col" class="numeric">Now</th>
                  <th scope="col" class="numeric">Last seen</th>
                </tr>
              </thead>
              <tbody>
                {#each report.inactivePages as page (page.page)}
                  <tr>
                    <th scope="row" class="seo-label">
                      <a href={page.page} target="_blank" rel="noopener noreferrer" title={page.page}
                        >{pagePath(page.page)} <ExternalLink size={11} aria-hidden="true" /></a
                      >
                    </th>
                    <td class="numeric">{compactNumber(page.previousImpressions)}</td>
                    <td class="numeric muted">None reported</td>
                    <td class="numeric muted">{page.lastSeen ? day(page.lastSeen) : '—'}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <p class="muted">No pages went inactive.</p>
        {/if}
      </section>
    </div>
  {/if}
</section>

<style>
  .seo-opportunities {
    margin-bottom: 16px;
  }
  .eyebrow {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .seo-coverage {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 24px;
    margin: 0 0 8px;
  }
  .seo-coverage dt {
    font-size: 12px;
    color: var(--muted);
  }
  .seo-coverage dd {
    margin: 0;
  }
  .seo-rules {
    font-size: 13px;
    margin: 0 0 12px;
  }
  .seo-lists {
    row-gap: 16px;
  }
  h3 {
    font-size: 14px;
    margin: 0 0 8px;
  }
  .seo-label {
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .seo-label a {
    color: inherit;
    text-decoration: none;
  }
  .seo-label a:hover {
    color: var(--accent);
  }
</style>
