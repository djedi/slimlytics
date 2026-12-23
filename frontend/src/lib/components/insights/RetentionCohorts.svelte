<script lang="ts">
  import type { RetentionCell, RetentionCohortsReport } from '#lib/api.ts';

  let {
    report,
    loadFailed = false,
    onRetry
  }: {
    report: RetentionCohortsReport | null;
    loadFailed?: boolean;
    onRetry?: () => void;
  } = $props();

  const LONG_TERM = { 'next-day': 'Next day', 'next-week': 'Next week', 'next-month': 'Next month' };
  const span = (minutes: number) => (minutes < 60 ? `${minutes} min` : `${minutes / 60} h`);
  const expired = $derived(report?.cohorts.filter((cohort) => cohort.status === 'unavailable').length ?? 0);
  // Newest first; days without visits add nothing to read.
  const rows = $derived(report?.cohorts.filter((cohort) => cohort.visitors).reverse() ?? []);
</script>

{#snippet cells(intervals: RetentionCell[], minimum: number)}
  {#each intervals as cell (cell.key)}
    <td class={cell.status}>
      {#if cell.status === 'available' && cell.rate !== null}
        <strong>{Math.round(cell.rate * 100)}%</strong>
        <small>{cell.returned?.toLocaleString()} of {cell.eligible?.toLocaleString()}</small>
      {:else if cell.status === 'insufficient'}
        Too few <small>{cell.eligible} of {minimum} needed</small>
      {:else if cell.status === 'incomplete'}
        Incomplete
      {:else}
        Unavailable
      {/if}
    </td>
  {/each}
{/snippet}

{#if loadFailed}
  <div class="panel insight-section" role="alert">
    Return cohorts could not be loaded.
    {#if report}Showing the last successful report.{/if}
    <button class="secondary button" onclick={onRetry}>Retry</button>
  </div>
{/if}
{#if report}
<section class="panel insight-section" aria-labelledby="retention-title">
  <div class="panel-head">
    <div>
      <h2 id="retention-title">Same-day return cohorts</h2>
      <p class="panel-sub">
        Of the visitors who arrived on a day, the share who came back later that day after at least
        {report.inactivityMinutes} minutes away.
      </p>
    </div>
  </div>

  {#if rows.length}
    <div class="table-wrap">
      <table aria-label="Same-day return cohorts">
        <thead>
          <tr>
            <th scope="col">Arrived (UTC day)</th>
            <th scope="col">Visitors</th>
            {#each report.intervals as interval (interval.key)}
              <th scope="col">Back after {span(interval.startMinutes)} – {span(interval.endMinutes)}</th>
            {/each}
          </tr>
        </thead>
        <tbody>
          <tr class="pooled">
            <th scope="row">All complete days</th>
            <td>{rows.reduce((sum, row) => sum + (row.status === 'complete' ? (row.visitors ?? 0) : 0), 0).toLocaleString()}</td>
            {@render cells(report.summary, report.minEligible)}
          </tr>
          {#each rows as row (row.date)}
            <tr>
              <th scope="row">{row.date}</th>
              <td>{row.visitors?.toLocaleString()}</td>
              {@render cells(row.intervals, report.minEligible)}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="limits">
      Each rate counts only visitors whose whole window ended before midnight UTC, so later
      arrivals are left out of the longer windows. Today stays incomplete until midnight UTC, and
      rates need at least {report.minEligible} eligible visitors. Days without visits are not listed.
    </p>
  {:else if expired < report.cohorts.length}
    <p class="empty">No eligible visits in this period.</p>
  {/if}
  {#if expired}
    <p class="limits">
      {expired === 1 ? '1 day is' : `${expired.toLocaleString()} days are`} unavailable because this
      site’s data retention no longer covers {expired === 1 ? 'it' : 'them'} in full.
    </p>
  {/if}

  <h3>Across days</h3>
  <ul class="long-term" aria-label="Retention across days">
    {#each report.longTerm as item (item.key)}
      <li><span>{LONG_TERM[item.key]}</span> <strong>Unavailable</strong></li>
    {/each}
  </ul>
  <p class="limits">
    Slimlytics replaces visitor identifiers every day at midnight UTC and never links them, so it
    cannot tell whether someone returned on another day. This is a privacy guarantee, not missing data.
  </p>
</section>
{/if}

<style>
  td strong, td small { display: block; }
  .insufficient, .incomplete, .unavailable { opacity: 0.75; }
  .pooled { font-weight: 600; }
  h3 { margin: 1.25rem 0 0.5rem; font-size: 1rem; }
  .long-term { list-style: none; padding: 0; margin: 0; display: flex; flex-wrap: wrap; gap: 0.75rem; }
  .long-term li { display: flex; flex-direction: column; gap: 0.25rem; min-width: 9rem; padding: 0.75rem; border: 1px dashed var(--border, #d0d7de); border-radius: 0.5rem; }
  .limits { font-size: 0.85rem; }
</style>
