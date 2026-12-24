<script lang="ts">
  import type { HeatmapFilter, HeatmapReport, HeatmapViewport } from '#lib/api.ts';

  let {
    report,
    onFilter,
    loadFailed = false,
    onRetry
  }: {
    report: HeatmapReport | null;
    onFilter: (filter: Required<HeatmapFilter>) => void;
    loadFailed?: boolean;
    onRetry?: () => void;
  } = $props();

  const VIEWPORTS: Record<HeatmapViewport, string> = {
    mobile: 'Mobile (under 768 px)',
    tablet: 'Tablet (768–1023 px)',
    desktop: 'Desktop (1024–1599 px)',
    wide: 'Wide (1600 px and up)'
  };
  const STEPS = 5;
  const total = $derived(report?.views ?? 0);
  const percent = (views: number) => `${Math.round((views / Math.max(total, 1)) * 100)}%`;
  const band = (index: number, count: number) => `${(index * 100) / count}–${((index + 1) * 100) / count}%`;
  const busiest = $derived(Math.max(1, ...(report?.clicks.map((cell) => cell.views) ?? [])));
  const grid = $derived.by(() => {
    if (!report?.sufficient) return [];
    const { columns, rows, clicks } = report;
    const views = new Map(clicks.map((cell) => [cell.row * columns + cell.column, cell.views]));
    return Array.from({ length: rows * columns }, (_, index) => {
      const count = views.get(index);
      const place = `${band(Math.floor(index / columns), rows)} down, ${band(index % columns, columns)} across`;
      return count === undefined
        ? { step: undefined, title: `${place}: no reportable clicks` }
        : { step: Math.ceil((count / busiest) * STEPS), title: `${place}: ${count.toLocaleString()} views (${percent(count)})` };
    });
  });
  const top = $derived([...(report?.clicks ?? [])].sort((a, b) => b.views - a.views).slice(0, 10));
</script>

{#if loadFailed}
  <div class="panel insight-section" role="alert">
    Heatmaps could not be loaded.
    {#if report}Showing the last successful report.{/if}
    <button class="secondary button" onclick={onRetry}>Retry</button>
  </div>
{/if}
{#if report}
<section class="panel insight-section" aria-labelledby="heatmap-title">
  <div class="panel-head">
    <div>
      <h2 id="heatmap-title">Heatmaps</h2>
      <p class="panel-sub">
        Where sampled page views were clicked and how far they were scrolled, as counts only. No
        recordings, page content or visitor identifiers.
      </p>
    </div>
    {#if report.path !== null}
      {@const path = report.path}
      <div class="filters">
        <label>
          Page
          <select value={path} onchange={(event) => onFilter({ path: event.currentTarget.value, viewport: null })}>
            {#each report.pages as page (page)}<option value={page}>{page}</option>{/each}
          </select>
        </label>
        <label>
          Screen width
          <select
            value={report.viewport}
            onchange={(event) => onFilter({ path, viewport: event.currentTarget.value as HeatmapViewport })}
          >
            {#each report.viewports as item (item.viewport)}
              <option value={item.viewport}>{VIEWPORTS[item.viewport]}{item.views === null ? ' – too few views' : ''}</option>
            {/each}
          </select>
        </label>
      </div>
    {/if}
  </div>

  {#if report.path === null}
    <p class="empty">
      Heatmaps are off. An owner or admin can enable them for individual public pages in this
      site’s settings.
    </p>
  {:else if !report.sufficient}
    <p class="empty">
      Fewer than {report.minViews} sampled views of <code>{report.path}</code> at this screen width in
      this period, so nothing is shown.
    </p>
  {:else}
    <div class="body">
      <figure>
        <div class="map">
          <div class="grid" style:--columns={report.columns} aria-hidden="true">
            {#each grid as cell, index (index)}<span class="cell" data-step={cell.step} title={cell.title}></span>{/each}
          </div>
          <div class="reach" aria-hidden="true">
            {#each report.scroll as row (row.row)}
              <span title={`${band(row.row, report.rows)} down: ${row.views === null ? `fewer than ${report.minCount} views` : `seen in ${percent(row.views)}`}`}>
                <i style:width={row.views === null ? '0' : percent(row.views)}></i>
              </span>
            {/each}
          </div>
        </div>
        <figcaption>
          <span class="legend">Fewer clicks {#each { length: STEPS } as _, step (step)}<span class="cell" data-step={step + 1}></span>{/each} More</span>
          <span>Bars: share that saw each part. Top of the page is at the top.</span>
        </figcaption>
      </figure>
      <div class="tables">
        <p><strong>{total.toLocaleString()}</strong> sampled views</p>
        {#if top.length}
          <div class="table-wrap">
            <table aria-label="Most clicked areas">
              <thead><tr><th scope="col">Down the page</th><th scope="col">Across</th><th scope="col">Clicked in</th></tr></thead>
              <tbody>
                {#each top as cell (`${cell.row}-${cell.column}`)}
                  <tr><td>{band(cell.row, report.rows)}</td><td>{band(cell.column, report.columns)}</td><td>{percent(cell.views)} ({cell.views.toLocaleString()})</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
        {:else}
          <p class="empty">No area was clicked in at least {report.minCount} views.</p>
        {/if}
        <details>
          <summary>Scroll reach by section</summary>
          <div class="table-wrap">
            <table aria-label="Scroll reach">
              <thead><tr><th scope="col">Down the page</th><th scope="col">Seen in</th></tr></thead>
              <tbody>
                {#each report.scroll as row (row.row)}
                  <tr><td>{band(row.row, report.rows)}</td><td>{row.views === null ? `Fewer than ${report.minCount} views` : percent(row.views)}</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
        </details>
      </div>
    </div>
    <p class="limits">
      Each area counts once per sampled view. Counts are rounded down to a multiple of {report.minCount}.
      {#if report.clicksWithheld}Some areas with fewer than {report.minCount} views are hidden.{/if}
      Data is deleted after {report.retentionDays} days.
    </p>
  {/if}
</section>
{/if}

<style>
  .panel-head { display: flex; justify-content: space-between; gap: 1rem; align-items: flex-start; flex-wrap: wrap; }
  .filters { display: flex; gap: 0.75rem; flex-wrap: wrap; }
  .filters label { display: flex; flex-direction: column; gap: 0.25rem; font-size: 0.85rem; }
  .filters select { max-width: 16rem; }
  .body { display: flex; flex-wrap: wrap; gap: 1.5rem; margin-top: 1rem; }
  figure { margin: 0; flex: 1 1 18rem; max-width: 30rem; }
  .map { display: grid; grid-template-columns: 1fr 4.5rem; gap: 0.75rem; }
  .grid { display: grid; grid-template-columns: repeat(var(--columns), 1fr); grid-auto-rows: 1.25rem; gap: 2px; }
  .cell { background: var(--surface-2); border-radius: 2px; }
  /* One hue, light to dark over the panel surface, so both themes keep the same order. */
  .cell[data-step='1'] { background: color-mix(in srgb, var(--blue) 25%, var(--surface-2)); }
  .cell[data-step='2'] { background: color-mix(in srgb, var(--blue) 43%, var(--surface-2)); }
  .cell[data-step='3'] { background: color-mix(in srgb, var(--blue) 62%, var(--surface-2)); }
  .cell[data-step='4'] { background: color-mix(in srgb, var(--blue) 81%, var(--surface-2)); }
  .cell[data-step='5'] { background: var(--blue); }
  .reach { display: grid; grid-auto-rows: 1.25rem; gap: 2px; }
  .reach span { display: flex; align-items: center; }
  .reach i { display: block; height: 0.5rem; background: var(--muted); border-radius: 0 4px 4px 0; }
  figcaption { display: flex; flex-direction: column; gap: 0.25rem; margin-top: 0.5rem; font-size: 0.85rem; color: var(--muted); }
  .legend { display: flex; align-items: center; gap: 2px; }
  .legend .cell { width: 1rem; height: 0.75rem; }
  .legend .cell:first-of-type { margin-left: 0.35rem; }
  .legend .cell:last-of-type { margin-right: 0.35rem; }
  .tables { flex: 1 1 18rem; min-width: 0; }
  .tables td, .tables th { white-space: nowrap; }
  .limits { font-size: 0.85rem; }
</style>
