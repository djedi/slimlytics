<script lang="ts">
  import { LayoutGrid, Table } from '@lucide/svelte';
  import type { PortfolioLayout } from '#lib/comparison.ts';
  let { value, onchange }: { value: PortfolioLayout; onchange: (value: PortfolioLayout) => void } = $props();
</script>

<div class="view-toggle" role="group" aria-label="Layout">
  <button type="button" aria-pressed={value === 'cards'} onclick={() => onchange('cards')}>
    <LayoutGrid size={14} aria-hidden="true" /> Cards
  </button>
  <button type="button" aria-pressed={value === 'table'} onclick={() => onchange('table')}>
    <Table size={14} aria-hidden="true" /> Table
  </button>
</div>

<style>
  .view-toggle {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 10px;
    overflow: hidden;
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 6px 10px;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
  }
  button[aria-pressed='true'] {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--accent);
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
</style>
