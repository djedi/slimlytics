<script lang="ts">
  // A read-only shared dashboard or embedded chart. It renders only what the payload contains;
  // the server already reduced it to the metrics the owner chose.
  import TrafficChart from '#lib/components/TrafficChart.svelte';
  import { SHARE_METRICS, type ShareMetric, type SharedMetric, type SharedView } from '#lib/shares.ts';

  import { safeAccent, safeLogo } from '#lib/branding.ts';

  let { view, embed = false }: { view: Extract<SharedView, { locked: false }>; embed?: boolean } = $props();
  const brand = $derived(view.brand ?? null);
  const logo = $derived(safeLogo(brand?.logo));
  // Decorative only: text keeps the theme's own readable colors.
  const accent = $derived(safeAccent(brand?.accentColor));

  const number = (value: number) => value.toLocaleString();
  const label = (key: string) => SHARE_METRICS.find((m) => m.key === key)?.label ?? key;
  const change = (metric: SharedMetric) =>
    metric.changePercent === null ? '' : `${metric.changePercent >= 0 ? '+' : ''}${metric.changePercent.toFixed(0)}%`;
  const duration = (seconds: number) => {
    const s = Math.round(seconds);
    return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
  };
  const counts = $derived(
    (['visitors', 'pageViews', 'sessions'] as const).flatMap((key) => {
      const metric = view.data.stats[key];
      return metric ? [{ key, metric }] : [];
    })
  );
  const tables = $derived(
    Object.entries(view.data.reports) as [ShareMetric, { value: string; views: number; visitors: number }[]][]
  );
  const range = $derived(
    `${new Date(`${view.range.from}T00:00:00`).toLocaleDateString()} – ${new Date(`${view.range.to}T00:00:00`).toLocaleDateString()}`
  );
</script>

<article class="shared" class:embed>
  <header class:accented={accent} style:border-color={accent}>
    {#if brand}
      <p class="brand-line">
        {#if logo}<img src={logo} alt={brand.name} />{:else}<strong>{brand.name}</strong>{/if}
      </p>
    {/if}
    <h1>{view.label}</h1>
    <p class="muted">{view.siteName} · last {view.range.days} days ({range})</p>
  </header>

  {#if counts.length || view.data.stats.bounceRate !== undefined || view.data.stats.avgDuration !== undefined}
    <dl class="tiles">
      {#each counts as { key, metric } (key)}
        <div>
          <dt>{label(key)}</dt>
          <dd>{number(metric.current)}</dd>
          {#if change(metric)}<small class="muted">{change(metric)} vs previous {view.range.days} days</small>{/if}
        </div>
      {/each}
      {#if view.data.stats.bounceRate !== undefined}
        <div><dt>Bounce rate</dt><dd>{view.data.stats.bounceRate.toFixed(0)}%</dd></div>
      {/if}
      {#if view.data.stats.avgDuration !== undefined}
        <div><dt>Visit duration</dt><dd>{duration(view.data.stats.avgDuration)}</dd></div>
      {/if}
    </dl>
  {/if}

  {#if view.data.trend}
    <section class="chart" aria-label="Traffic chart">
      <TrafficChart trend={view.data.trend} />
    </section>
  {/if}

  {#if tables.length}
    <div class="tables">
      {#each tables as [key, rows] (key)}
        <section>
          <h2>{label(key)}</h2>
          {#if rows.length === 0}
            <p class="muted">No data in this period.</p>
          {:else}
            <table>
              <thead><tr><th scope="col">Name</th><th scope="col">Visitors</th><th scope="col">Views</th></tr></thead>
              <tbody>
                {#each rows as row, index (index)}
                  <tr><td>{row.value}</td><td>{number(row.visitors)}</td><td>{number(row.views)}</td></tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </section>
      {/each}
    </div>
  {/if}

  {#if view.attribution || brand?.footer}
    <footer>
      {#if brand?.footer}<p>{brand.footer}</p>{/if}
      {#if view.attribution}
        <a href="https://slimlytics.com/" target="_blank" rel="noopener noreferrer">Privacy-first stats by Slimlytics</a>
      {/if}
    </footer>
  {/if}
</article>

<style>
  .shared {
    display: grid;
    gap: 20px;
    max-width: 1080px;
    margin: 0 auto;
    padding: 24px 16px;
  }
  .shared.embed {
    padding: 8px;
    gap: 12px;
  }
  header h1 {
    margin: 0;
    font-size: 1.5rem;
  }
  .embed header h1 {
    font-size: 1.1rem;
  }
  header p {
    margin: 4px 0 0;
  }
  header.accented {
    border-bottom: 3px solid;
    padding-bottom: 12px;
  }
  header .brand-line {
    margin: 0 0 12px;
  }
  .brand-line img {
    display: block;
    max-width: 200px;
    max-height: 56px;
    padding: 6px;
    border-radius: 6px;
    background: #fff;
  }
  .embed .brand-line img {
    max-height: 32px;
  }
  footer p {
    margin: 0 0 4px;
    overflow-wrap: anywhere;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 12px;
    margin: 0;
  }
  .tiles div {
    border: 1px solid var(--line, #ddd);
    border-radius: 10px;
    padding: 12px;
    display: grid;
    gap: 4px;
  }
  .tiles dt {
    font-size: 12px;
    font-weight: 700;
  }
  .tiles dd {
    margin: 0;
    font-size: 1.6rem;
    font-weight: 700;
  }
  .tables {
    display: grid;
    gap: 16px;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  }
  .tables h2 {
    font-size: 1rem;
    margin: 0 0 8px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th,
  td {
    text-align: left;
    padding: 4px 6px;
    border-bottom: 1px solid var(--line, #eee);
  }
  td:not(:first-child),
  th:not(:first-child) {
    text-align: right;
  }
  td:first-child {
    word-break: break-all;
  }
  footer {
    font-size: 12px;
    text-align: right;
  }
</style>
