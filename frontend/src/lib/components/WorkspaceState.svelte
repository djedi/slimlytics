<script lang="ts">
  import { Globe2, Plus } from '@lucide/svelte';
  import type { WorkspaceStatus } from '#lib/workspace-state.ts';

  let {
    status,
    error,
    staleAt = null,
    trackingWarning = false,
    onretry,
    onadd
  }: {
    status: WorkspaceStatus;
    error: string;
    /** When the stale sites still on screen were loaded; only set for the same account and query. */
    staleAt?: Date | null;
    /** Sites exist but none recorded traffic: a hint about installation, not an error. */
    trackingWarning?: boolean;
    onretry: () => void;
    onadd: () => void;
  } = $props();

  const stamp = (value: Date) =>
    value.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
</script>

{#if status === 'loading'}
  <div class="workspace-skeleton" role="status" aria-label="Loading your sites" aria-busy="true">
    {#each [0, 1, 2] as index (index)}<div class="skeleton-card" aria-hidden="true"></div>{/each}
  </div>
{:else if status === 'reauth'}
  <div class="alert page-alert" role="alert">
    <span>Your session expired. Sign in again to see your sites.</span>
    <a href="/login">Sign in again</a>
  </div>
{:else if status === 'error'}
  <div class="alert page-alert" role="alert">
    <span>
      We couldn’t load your sites: {error}
      {#if staleAt}
        Showing data from <time datetime={staleAt.toISOString()}>{stamp(staleAt)}</time>.
      {/if}
    </span>
    <button onclick={onretry}>Retry</button>
  </div>
{:else if status === 'ready' && trackingWarning}
  <div class="alert page-alert tracking-alert" role="status">
    <span>No visits recorded on any site in this period. If you just added a site, check that the tracker is installed.</span>
    <a href="/docs#tracking-setup">Tracking setup</a>
  </div>
{:else if status === 'empty'}
  <div class="empty large">
    <Globe2 size={34} /><h2>No sites yet</h2>
    <p>Add your first website to begin measuring private, useful analytics.</p>
    <button class="primary" onclick={onadd}><Plus />Add your first site</button>
  </div>
{/if}

<style>
  .workspace-skeleton {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 16px;
  }
  .skeleton-card {
    height: 160px;
    border-radius: 12px;
    background: linear-gradient(90deg, var(--surface-2, #eee) 25%, var(--surface-3, #f6f6f6) 50%, var(--surface-2, #eee) 75%);
    background-size: 200% 100%;
    animation: shimmer 1.4s infinite linear;
  }
  @keyframes shimmer {
    to { background-position: -200% 0; }
  }
  @media (prefers-reduced-motion: reduce) {
    .skeleton-card { animation: none; }
  }
</style>
