<script lang="ts">
  import { Target } from '@lucide/svelte';
  import type { LandingCheck, SearchLandingsReport } from '#lib/api.ts';
  import { compactNumber } from '#lib/ui.ts';

  let { report }: { report: SearchLandingsReport } = $props();

  const t = $derived(report.thresholds);
  const percent = (value: number) => `${(value * 100).toFixed(1)}%`;
  const signedPercent = (value: number) => `${value < 0 ? '−' : '+'}${Math.abs(Math.round(value * 100))}%`;
  const position = (value: number | null) => (value === null ? '—' : value.toFixed(1));
  const clicks = (value: number) => `+${Math.round(value).toLocaleString()} clicks`;
  const pagePath = (url: string) => {
    try {
      return new URL(url).pathname;
    } catch {
      return url;
    }
  };
  function reason(check: LandingCheck) {
    switch (check.reason) {
      case 'notConnected':
        return 'Connect Google Search Console to check this.';
      case 'noData':
        return 'No query and page rows from Google Search Console in the selected period.';
      case 'noOrganicLandings':
        return 'No Organic Search landings were tracked in the selected period.';
      case 'insufficientDays':
        return `Correlations need at least ${t.minCorrelationDays} synced days.`;
      case 'insufficientConversions':
        return `Correlations need at least ${t.minConversions} goal completions in the period.`;
      default:
        return 'Not checked.';
    }
  }
</script>

<section class="panel search-landings" aria-label="Search landings">
  <div class="panel-head">
    <div>
      <p class="eyebrow"><Target size={13} aria-hidden="true" /> Landing pages</p>
      <h2>Competing pages, content gaps and valuable landings</h2>
    </div>
  </div>

  <p class="muted rules">
    Queries need at least {t.minQueryImpressions} impressions. A page competes when it holds at least
    {percent(t.minCompetitorShare)} of a query's impressions. A landing is weak when its CTR is below
    {Math.round(t.weakCtrRatio * 100)}% of the benchmark for its position (top {t.maxWeakPosition}). Click estimates are
    benchmark-based, not forecasts: {report.assumptions.ctrCurveNote}
  </p>

  <div class="two-col lists">
    <section>
      <h3>Competing pages</h3>
      {#if !report.checks.competingPages.evaluated}
        <p class="muted">{reason(report.checks.competingPages)}</p>
      {:else if report.competingPages.length}
        <div class="table-wrap">
          <table aria-label="Competing pages">
            <thead>
              <tr>
                <th scope="col">Query</th>
                <th scope="col">Pages (share · pos.)</th>
                <th scope="col" class="numeric">If consolidated</th>
              </tr>
            </thead>
            <tbody>
              {#each report.competingPages as item (item.query)}
                <tr>
                  <th scope="row" class="label" title={item.query}>{item.query}</th>
                  <td>
                    <ul class="pages">
                      {#each item.pages as page (page.page)}
                        <li title={page.page}>
                          {pagePath(page.page)}
                          <span class="muted">{percent(page.share)} · {position(page.position)}</span>
                          {#if page.page === item.primaryPage}<span class="badge">best</span>{/if}
                        </li>
                      {/each}
                    </ul>
                  </td>
                  <td class="numeric" title={item.estimate.method}><strong>{clicks(item.estimate.incrementalClicks)}</strong></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
        <p class="muted note">{report.competingPages[0].estimate.method}</p>
      {:else}
        <p class="muted">No competing pages met the sample floor.</p>
      {/if}
    </section>

    <section>
      <h3>Weak landing matches</h3>
      {#if !report.checks.weakLandings.evaluated}
        <p class="muted">{reason(report.checks.weakLandings)}</p>
      {:else if report.weakLandings.length}
        <div class="table-wrap">
          <table aria-label="Weak landing matches">
            <thead>
              <tr>
                <th scope="col">Query → page</th>
                <th scope="col" class="numeric">CTR / typical</th>
                <th scope="col" class="numeric">Potential</th>
              </tr>
            </thead>
            <tbody>
              {#each report.weakLandings as item (`${item.query}\n${item.page}`)}
                <tr>
                  <th scope="row" class="label" title={`${item.query} → ${item.page}`}>
                    {item.query}
                    <span class="muted">→ {pagePath(item.page)}</span>
                    {#if !item.queryTermsInPath}<span class="badge">query terms not in URL</span>{/if}
                  </th>
                  <td class="numeric muted">{percent(item.ctr)} / {percent(item.expectedCtr)} at {position(item.position)}</td>
                  <td class="numeric" title={item.estimate.method}><strong>{clicks(item.estimate.incrementalClicks)}</strong></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">No weak landing matches met the sample floor.</p>
      {/if}
    </section>

    <section>
      <h3>Attributed conversions</h3>
      <p class="muted note">{report.assumptions.attribution}</p>
      {#if !report.checks.valuableLandings.evaluated}
        <p class="muted">{reason(report.checks.valuableLandings)}</p>
      {:else if report.valuableLandings.length}
        <div class="table-wrap">
          <table aria-label="Attributed organic landings">
            <thead>
              <tr>
                <th scope="col">Landing page</th>
                <th scope="col" class="numeric">Converting sessions</th>
                <th scope="col" class="numeric">Rate</th>
                <th scope="col" class="numeric">vs. organic avg.</th>
                <th scope="col" class="numeric">Search clicks</th>
              </tr>
            </thead>
            <tbody>
              {#each report.valuableLandings as item (item.path)}
                <tr>
                  <th scope="row" class="label" title={item.topQueries?.map((q) => q.query).join(', ') ?? item.path}>{item.path}</th>
                  <td class="numeric">{item.convertingSessions.toLocaleString()} of {item.organicSessions.toLocaleString()}</td>
                  <td class="numeric"><strong>{percent(item.conversionRate)}</strong></td>
                  <td class="numeric">{signedPercent(item.lift)}</td>
                  <td class="numeric muted">{item.searchClicks === null ? 'Not reported' : compactNumber(item.searchClicks)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">No organic landing page converts above the organic average.</p>
      {/if}
      {#if report.suppressed.valuableLandings}
        <p class="muted note">
          {report.suppressed.valuableLandings} landing pages hidden: under {t.minSessions} organic sessions or
          {t.minConversions} converting sessions.
        </p>
      {/if}
    </section>

    <section>
      <h3>Aggregate correlations</h3>
      <p class="muted note">{report.assumptions.correlation}</p>
      {#if !report.checks.correlations.evaluated}
        <p class="muted">{reason(report.checks.correlations)}</p>
      {:else if report.correlations.length}
        <div class="table-wrap">
          <table aria-label="Aggregate correlations">
            <thead>
              <tr>
                <th scope="col">Page</th>
                <th scope="col" class="numeric">Search clicks</th>
                <th scope="col" class="numeric">Days</th>
                <th scope="col" class="numeric">Correlation</th>
              </tr>
            </thead>
            <tbody>
              {#each report.correlations as item (item.page)}
                <tr>
                  <th scope="row" class="label" title={item.page}>{pagePath(item.page)}</th>
                  <td class="numeric">{compactNumber(item.searchClicks)}</td>
                  <td class="numeric muted">{item.days}</td>
                  <td class="numeric"><strong>{item.coefficient.toFixed(2)}</strong></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">No page qualified. Correlation requires at least {t.minCorrelationDays} reported page days,
          {t.minPageClicks} clicks and {t.minConversions} site goals on those days, with variation in both series.</p>
      {/if}
    </section>
  </div>
</section>

<style>
  .search-landings {
    margin-bottom: 16px;
  }
  .eyebrow {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .rules,
  .note {
    font-size: 13px;
    margin: 0 0 12px;
  }
  .lists {
    row-gap: 16px;
  }
  h3 {
    font-size: 14px;
    margin: 0 0 8px;
  }
  .label {
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pages {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .badge {
    display: inline-block;
    margin-left: 4px;
    padding: 0 6px;
    border-radius: 999px;
    font-size: 11px;
    background: var(--surface-2, rgba(127, 127, 127, 0.15));
  }
</style>
