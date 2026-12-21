<script lang="ts">
  import { ArrowDown, ArrowUp, ArrowUpDown } from '@lucide/svelte';
  import type { Site } from '#lib/api.ts';
  import { appHref, compareText, periodText, type DateRange } from '#lib/app-routes.ts';
  import {
    comparisonRows,
    formatMoney,
    opportunityAvailable,
    primaryCurrency,
    revenueTotals,
    sortRows,
    type SortDirection,
    type SortKey
  } from '#lib/comparison.ts';
  import { compactNumber } from '#lib/ui.ts';
  import ChangeBadge from './ChangeBadge.svelte';
  import Sparkline from './Sparkline.svelte';

  let {
    sites,
    range,
    showRevenue = false,
    pinned = []
  }: { sites: Site[]; range: DateRange; showRevenue?: boolean; pinned?: string[] } = $props();

  let sortKey = $state<SortKey>('visitors');
  let direction = $state<SortDirection>('desc');

  const rows = $derived(comparisonRows(sites));
  const canOpportunity = $derived(opportunityAvailable(rows));
  const currency = $derived(primaryCurrency(rows));
  const hasRevenue = $derived(showRevenue && rows.some((row) => row.revenue.length > 0));
  // An opportunity sort left over from data that no longer has a comparison falls back.
  const activeKey = $derived<SortKey>((sortKey === 'opportunity' && !canOpportunity) || (sortKey === 'revenue' && !hasRevenue) ? 'visitors' : sortKey);
  const sorted = $derived.by(() => {
    const ordered = sortRows(rows, activeKey, direction, currency);
    const pins = new Set(pinned);
    return [...ordered.filter((row) => pins.has(row.site.id)), ...ordered.filter((row) => !pins.has(row.site.id))];
  });
  const loaded = $derived(rows.filter((row) => !row.missing));
  const missing = $derived(rows.length - loaded.length);
  const totalVisitors = $derived(loaded.reduce((sum, row) => sum + (row.visitors ?? 0), 0));
  const totalPageViews = $derived(loaded.reduce((sum, row) => sum + (row.pageViews ?? 0), 0));
  const totalDelta = $derived(loaded.reduce((sum, row) => sum + (row.delta ?? 0), 0));
  const totalRevenue = $derived(revenueTotals(rows));
  const compare = $derived(compareText(range));

  function sortBy(key: SortKey) {
    if (activeKey === key) direction = direction === 'asc' ? 'desc' : 'asc';
    else {
      sortKey = key;
      direction = key === 'name' ? 'asc' : 'desc';
    }
  }
  const ariaSort = (key: SortKey) => (activeKey === key ? (direction === 'asc' ? 'ascending' : 'descending') : 'none');
  const signed = (value: number) => (value > 0 ? `+${compactNumber(value)}` : value < 0 ? `−${compactNumber(-value)}` : '0');
  const columns = $derived<Array<{ key: SortKey; label: string; hint?: string }>>([
    { key: 'name', label: 'Site' },
    { key: 'visitors', label: 'Visitors' },
    { key: 'delta', label: 'Δ Visitors', hint: compare },
    { key: 'change', label: 'Change', hint: compare },
    { key: 'pageViews', label: 'Page views' },
    ...(hasRevenue ? [{ key: 'revenue' as const, label: 'Revenue', hint: currency ? `sorted by ${currency}` : 'sorted by revenue without a currency' }] : []),
    ...(canOpportunity ? [{ key: 'opportunity' as const, label: 'Opportunity', hint: `visitors lost ${compare}` }] : [])
  ]);
</script>

<div class="comparison-scroll">
  <table class="comparison">
    <caption class="sr-only">Site comparison {periodText(range.period)}</caption>
    <thead>
      <tr>
        {#each columns as column (column.key)}
          {#if column.key === 'name'}
            <th scope="col" aria-sort={ariaSort('name')}>
              <button type="button" onclick={() => sortBy('name')}>Site {@render icon('name')}</button>
            </th>
            <th scope="col"><span class="sr-only">Trend</span></th>
          {:else}
            <th scope="col" class="num" aria-sort={ariaSort(column.key)}>
              <button type="button" onclick={() => sortBy(column.key)} title={column.hint}>
                {column.label}{#if column.hint}<span class="sr-only">, {column.hint}</span>{/if}
                {@render icon(column.key)}
              </button>
            </th>
          {/if}
        {/each}
      </tr>
    </thead>
    <tbody>
      {#each sorted as row (row.site.id)}
        <tr class:missing={row.missing}>
          <th scope="row">
            <a href={appHref(row.site.id, 'overview', range)}>{row.site.name}</a>
            {#if row.missing}<small>Stats unavailable</small>{/if}
          </th>
          <td>
            {#if !row.missing}<Sparkline values={row.trend} label={`${row.site.name} visitors trend ${periodText(range.period)}`} />{/if}
          </td>
          <td class="num">{row.visitors === null ? '—' : compactNumber(row.visitors)}</td>
          <td class="num">{row.delta === null ? '—' : signed(row.delta)}</td>
          <td class="num">
            {#if row.missing}—{:else if row.change === null}<small>No prior data</small>{:else}<ChangeBadge change={row.change} label={compare} />{/if}
          </td>
          <td class="num">{row.pageViews === null ? '—' : compactNumber(row.pageViews)}</td>
          {#if hasRevenue}
            <td class="num revenue">
              {#each row.revenue as item (item.currency ?? '')}
                <span>{formatMoney(item.current, item.currency)}</span>
              {:else}—{/each}
            </td>
          {/if}
          {#if canOpportunity}
            <td class="num">{row.opportunity === null ? '—' : compactNumber(row.opportunity)}</td>
          {/if}
        </tr>
      {/each}
    </tbody>
    <tfoot>
      <tr>
        <th scope="row">
          Total
          {#if missing}<small>Excludes {missing} {missing === 1 ? 'site whose stats' : 'sites whose stats'} couldn’t load</small>{/if}
        </th>
        <td></td>
        <td class="num">{loaded.length ? compactNumber(totalVisitors) : '—'}</td>
        <td class="num">{loaded.length && loaded.every(row => row.delta !== null) ? signed(totalDelta) : '—'}</td>
        <td></td>
        <td class="num">{loaded.length ? compactNumber(totalPageViews) : '—'}</td>
        {#if hasRevenue}
          <td class="num revenue">
            {#each totalRevenue as item (item.currency ?? '')}<span>{formatMoney(item.current, item.currency)}</span>{/each}
          </td>
        {/if}
        {#if canOpportunity}<td></td>{/if}
      </tr>
    </tfoot>
  </table>
</div>

{#snippet icon(key: SortKey)}
  {#if activeKey !== key}<ArrowUpDown size={12} aria-hidden="true" />
  {:else if direction === 'asc'}<ArrowUp size={12} aria-hidden="true" />
  {:else}<ArrowDown size={12} aria-hidden="true" />{/if}
{/snippet}

<style>
  .comparison-scroll {
    overflow-x: auto;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--surface);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  th,
  td {
    padding: 9px 12px;
    border-bottom: 1px solid var(--line);
    text-align: left;
    vertical-align: middle;
    white-space: nowrap;
  }
  .num {
    text-align: right;
  }
  thead th {
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
  }
  thead button {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  thead th[aria-sort='ascending'] button,
  thead th[aria-sort='descending'] button {
    color: var(--text, inherit);
  }
  tbody th a {
    color: inherit;
    font-weight: 600;
    text-decoration: none;
  }
  tbody th a:hover,
  tbody th a:focus-visible {
    color: var(--accent);
    text-decoration: underline;
  }
  small {
    display: block;
    color: var(--muted);
    font-size: 11px;
    font-weight: 400;
  }
  td.num small {
    display: inline;
  }
  .revenue span {
    display: block;
  }
  tr.missing td {
    color: var(--muted);
  }
  tfoot th,
  tfoot td {
    border-bottom: 0;
    font-weight: 700;
  }
</style>
