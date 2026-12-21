<script lang="ts">
  import type { Site } from '#lib/api.ts';
  import { overlaySeries } from '#lib/comparison.ts';
  import { compactNumber } from '#lib/ui.ts';

  const MAX_SERIES = 6;
  // Distinct hues plus a dash pattern each, so series never rely on color alone.
  const STYLES = [
    { color: '#3b82f6', dash: '' },
    { color: '#f59e0b', dash: '6 3' },
    { color: '#10b981', dash: '2 3' },
    { color: '#ec4899', dash: '8 3 2 3' },
    { color: '#8b5cf6', dash: '4 4' },
    { color: '#06b6d4', dash: '1 2' }
  ];
  const WIDTH = 600;
  const HEIGHT = 160;

  let { sites }: { sites: Site[] } = $props();

  const all = $derived(overlaySeries(sites));
  // Until the user picks, overlay the busiest sites.
  let chosen = $state<string[] | null>(null);
  const defaults = $derived(
    [...sites]
      .filter((site) => site.overview)
      .sort((a, b) => (b.overview?.visitors ?? 0) - (a.overview?.visitors ?? 0))
      .slice(0, 5)
      .map((site) => site.id)
  );
  const selected = $derived((chosen ?? defaults).filter((id) => all.series.some((item) => item.id === id)));
  const shown = $derived(
    selected.map((id) => all.series.find((item) => item.id === id)!).map((item, index) => ({ ...item, style: STYLES[index % STYLES.length] }))
  );
  const peak = $derived(Math.max(0, ...shown.flatMap((item) => item.values.filter((value): value is number => value !== null))));
  const max = $derived(Math.max(1, peak));
  const x = (index: number) => (all.dates.length > 1 ? (index / (all.dates.length - 1)) * WIDTH : WIDTH / 2);
  const y = (value: number) => HEIGHT - (value / max) * (HEIGHT - 4) - 2;
  function path(values: Array<number | null>) {
    let d = '';
    let drawing = false;
    values.forEach((value, index) => {
      if (value === null) {
        drawing = false;
        return;
      }
      d += `${drawing ? 'L' : 'M'}${x(index).toFixed(1)},${y(value).toFixed(1)} `;
      drawing = true;
    });
    return d.trim();
  }
  const label = $derived(
    shown.length
      ? `Visitors by day for ${shown.map((item) => item.name).join(', ')}; peak ${compactNumber(peak)}`
      : 'No sites selected for the overlay chart'
  );
  const gaps = $derived(shown.filter((item) => item.missingDays > 0));

  function toggle(id: string) {
    const current = selected;
    chosen = current.includes(id) ? current.filter((item) => item !== id) : [...current, id];
  }
</script>

<section class="overlay" aria-label="Compare sites over time">
  <div class="head">
    <h4>Visitors over time</h4>
    <fieldset>
      <legend class="sr-only">Sites on the chart (up to {MAX_SERIES})</legend>
      {#each sites as site (site.id)}
        {@const index = selected.indexOf(site.id)}
        {@const unavailable = !site.overview}
        <label class:off={index < 0}>
          <input
            type="checkbox"
            checked={index >= 0}
            disabled={unavailable || (index < 0 && selected.length >= MAX_SERIES)}
            onchange={() => toggle(site.id)}
          />
          {#if index >= 0}<i aria-hidden="true" style={`--swatch:${STYLES[index % STYLES.length].color}`}></i>{/if}
          {site.name}{#if unavailable}<span class="muted"> (stats unavailable)</span>{/if}
        </label>
      {/each}
    </fieldset>
  </div>
  <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" role="img" aria-label={label}>
    {#each shown as item (item.id)}
      <path class="series" d={path(item.values)} stroke={item.style.color} stroke-dasharray={item.style.dash} />
      {#each item.values as value, i}
        {#if value !== null && item.values[i - 1] == null && item.values[i + 1] == null}
          <circle cx={x(i)} cy={y(value)} r="3" fill={item.style.color} />
        {/if}
      {/each}
    {/each}
  </svg>
  {#if all.dates.length}
    <div class="axis" aria-hidden="true"><span>{all.dates[0]}</span><span>{all.dates.at(-1)}</span></div>
  {/if}
  {#if gaps.length}
    <p class="note">Gaps mark days without data: {gaps.map((item) => `${item.name} (${item.missingDays} ${item.missingDays === 1 ? 'day' : 'days'})`).join(', ')}.</p>
  {/if}
</section>

<style>
  .overlay {
    display: grid;
    gap: 10px;
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--surface);
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }
  h4 {
    margin: 0;
    font-size: 14px;
  }
  fieldset {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
  }
  label.off {
    color: var(--muted);
  }
  label i {
    width: 14px;
    height: 3px;
    border-radius: 2px;
    background: var(--swatch);
  }
  svg {
    display: block;
    width: 100%;
    height: 160px;
    overflow: visible;
  }
  .series {
    fill: none;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }
  .axis {
    display: flex;
    justify-content: space-between;
    color: var(--muted);
    font-size: 11px;
  }
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 12px;
  }
</style>
