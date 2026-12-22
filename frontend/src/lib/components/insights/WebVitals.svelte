<script lang="ts">
  import type { WebVitalMetric, WebVitalSummary, WebVitalsFilter, WebVitalsReport } from '#lib/api.ts';
  import { DEVICE_LABELS, RATING_LABELS, VITAL_NAMES, formatVital, hasSamples, vital } from '#lib/web-vitals.ts';

  let {
    report,
    onFilter,
    loadFailed = false,
    onRetry
  }: {
    report: WebVitalsReport | null;
    onFilter: (filter: Required<WebVitalsFilter>) => void;
    loadFailed?: boolean;
    onRetry?: () => void;
  } = $props();

  const METRICS: WebVitalMetric[] = ['LCP', 'INP', 'CLS'];
  const percent = (value: number | null) => (value === null ? '—' : `${Math.round(value * 100)}%`);
  const cell = (metrics: WebVitalSummary[], metric: WebVitalMetric) => {
    const item = vital(metrics, metric);
    return item?.sufficient ? formatVital(metric, item.p75) : '—';
  };
  const collected = $derived(report !== null && hasSamples(report.metrics));
  const filtered = $derived(Boolean(report?.device || report?.path));
  const trend = $derived(report?.trend.filter((day) => hasSamples(day.metrics)) ?? []);
</script>

{#if loadFailed}
  <div class="panel insight-section" role="alert">
    Core Web Vitals could not be loaded.
    {#if report}Showing the last successful report.{/if}
    <button class="secondary button" onclick={onRetry}>Retry</button>
  </div>
{/if}
{#if report}
<section class="panel insight-section web-vitals" aria-labelledby="web-vitals-title">
  <div class="panel-head">
    <div>
      <h2 id="web-vitals-title">Core Web Vitals</h2>
      <p class="panel-sub">
        75th percentile of real page loads that opted in and were sampled.
        {#if report.coverage !== null}
          Estimated coverage: {percent(report.coverage)} of {report.pageViews.toLocaleString()} page views.
        {/if}
      </p>
    </div>
    <label class="vitals-device">
      Device
      <select
        value={report.device ?? ''}
        onchange={(event) => onFilter({ device: event.currentTarget.value || null, path: report.path })}
      >
        <option value="">All devices</option>
        {#each Object.entries(DEVICE_LABELS) as [value, label] (value)}<option {value}>{label}</option>{/each}
      </select>
    </label>
  </div>

  {#if filtered}
    <p class="vitals-filter">
      Filtered to
      {#if report.device}<strong>{DEVICE_LABELS[report.device] ?? report.device}</strong>{/if}
      {#if report.device && report.path} · {/if}
      {#if report.path}<code>{report.path}</code>{/if}
      <button class="secondary button" onclick={() => onFilter({ device: null, path: null })}>Clear filter</button>
    </p>
  {/if}

  {#if !collected}
    <p class="empty">
      No Core Web Vitals in this period. Add <code>data-web-vitals="true"</code> (and optionally
      <code>data-web-vitals-sample="0.25"</code>) to the tracker script; see the Web Vitals docs.
    </p>
  {:else}
    <ul class="vitals-summary" aria-label="Core Web Vitals at the 75th percentile">
      {#each METRICS as metric (metric)}
        {@const item = vital(report.metrics, metric)}
        <li class={item?.rating ?? 'insufficient'}>
          <span class="vital-name">{VITAL_NAMES[metric]}</span>
          {#if item?.sufficient}
            <strong>{formatVital(metric, item.p75)}</strong>
            <span>{item.rating ? RATING_LABELS[item.rating] : ''} · {item.samples.toLocaleString()} samples</span>
          {:else}
            <strong>—</strong>
            <span>Not enough samples ({item?.samples ?? 0} of {report.minSamples} needed)</span>
          {/if}
        </li>
      {/each}
    </ul>

    {#snippet table(label: string, heading: string, rows: { key: string; name: string; button?: string; coverage: number | null; metrics: WebVitalSummary[] }[])}
      <div class="table-wrap">
        <table aria-label={label}>
          <thead>
            <tr>
              <th scope="col">{heading}</th>
              {#each METRICS as metric (metric)}<th scope="col">{metric}</th>{/each}
              <th scope="col">Coverage</th>
            </tr>
          </thead>
          <tbody>
            {#each rows as row (row.key)}
              <tr>
                <th scope="row">
                  {#if row.button}
                    <button class="link" aria-label={row.button} onclick={() => onFilter({ device: report.device, path: row.key })}>{row.name}</button>
                  {:else}{row.name}{/if}
                </th>
                {#each METRICS as metric (metric)}<td class={vital(row.metrics, metric)?.rating ?? ''}>{cell(row.metrics, metric)}</td>{/each}
                <td>{percent(row.coverage)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/snippet}

    {#if report.devices.length}
      {@render table('Core Web Vitals by device', 'Device', report.devices.map((row) => ({ key: row.device, name: DEVICE_LABELS[row.device] ?? row.device, coverage: row.coverage, metrics: row.metrics })))}
    {/if}
    {#if report.pages.length}
      {@render table('Core Web Vitals by page', 'Page', report.pages.map((row) => ({ key: row.path, name: row.path, button: `Show trend for ${row.path}`, coverage: row.coverage, metrics: row.metrics })))}
    {/if}
    {#if trend.length}
      <div class="table-wrap">
        <table aria-label="Daily Core Web Vitals trend">
          <thead>
            <tr><th scope="col">Day</th>{#each METRICS as metric (metric)}<th scope="col">{metric}</th>{/each}</tr>
          </thead>
          <tbody>
            {#each trend as day (day.date)}
              <tr>
                <th scope="row">{day.date}</th>
                {#each METRICS as metric (metric)}<td class={vital(day.metrics, metric)?.rating ?? ''}>{cell(day.metrics, metric)}</td>{/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    <p class="limits">
      p75 is hidden below {report.minSamples} samples. Coverage depends on your sample rate, consent,
      and browser support (Safari and Firefox report only some metrics).
    </p>
  {/if}
</section>
{/if}

<style>
  .panel-head { display: flex; justify-content: space-between; gap: 1rem; align-items: flex-start; flex-wrap: wrap; }
  .vitals-device { display: flex; flex-direction: column; gap: 0.25rem; font-size: 0.85rem; }
  .vitals-filter { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .vitals-summary { list-style: none; padding: 0; margin: 1rem 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr)); gap: 0.75rem; }
  .vitals-summary li { display: flex; flex-direction: column; gap: 0.25rem; padding: 0.75rem; border-radius: 0.5rem; border: 1px solid var(--border, #d0d7de); border-left-width: 4px; }
  .vitals-summary strong { font-size: 1.5rem; }
  .vital-name { font-size: 0.85rem; }
  .good { border-left-color: #1a7f37; }
  .needs-improvement { border-left-color: #9a6700; }
  .poor { border-left-color: #cf222e; }
  td.good { color: #1a7f37; }
  td.needs-improvement { color: #9a6700; }
  td.poor { color: #cf222e; }
  .link { background: none; border: 0; padding: 0; color: inherit; text-decoration: underline; cursor: pointer; font: inherit; }
  .limits { font-size: 0.85rem; }
</style>
