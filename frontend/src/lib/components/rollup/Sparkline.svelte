<script lang="ts">
  /** A tiny trend line; null values (days without data) break the line instead of dropping to zero. */
  let { values, label, width = 96, height = 24 }: { values: Array<number | null>; label: string; width?: number; height?: number } = $props();

  const max = $derived(Math.max(0, ...values.filter((value): value is number => value !== null)));
  const path = $derived.by(() => {
    if (values.length === 0) return '';
    const step = values.length > 1 ? width / (values.length - 1) : 0;
    let d = '';
    let drawing = false;
    values.forEach((value, index) => {
      if (value === null) {
        drawing = false;
        return;
      }
      const x = Number((values.length > 1 ? index * step : width / 2).toFixed(2));
      const y = Number((max > 0 ? height - (value / max) * (height - 2) - 1 : height - 1).toFixed(2));
      d += `${drawing ? 'L' : 'M'}${x},${y} `;
      drawing = true;
    });
    return d.trim();
  });
</script>

<svg class="sparkline" viewBox={`0 0 ${width} ${height}`} {width} {height} role="img" aria-label={label}>
  <path d={path} />
  {#each values as value, i}
    {#if value !== null && values[i - 1] == null && values[i + 1] == null}
      <circle cx={values.length > 1 ? width * i / (values.length - 1) : width / 2}
        cy={height - 1 - value / Math.max(1, max) * (height - 2)} r="2" fill="var(--accent)" />
    {/if}
  {/each}
</svg>

<style>
  .sparkline {
    display: block;
    overflow: visible;
  }
  path {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
