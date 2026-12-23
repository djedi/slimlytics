<script lang="ts">
  import { FolderPlus, Palette, Pencil, Trash2 } from '@lucide/svelte';
  import { portfolioFilters, type Portfolio, type PortfolioFilter, type PortfolioGroup } from '#lib/portfolio.ts';

  let {
    sites,
    portfolio,
    filter,
    onfilter,
    onsave,
    ondelete,
    onbrand
  }: {
    sites: Array<{ id: string; name: string; domain: string }>;
    portfolio: Portfolio;
    filter: PortfolioFilter;
    onfilter: (next: PortfolioFilter) => void;
    /** Creates (no id) or updates a group; rejects with a user-facing message on failure. */
    onsave: (group: { id?: string; name: string; siteIds: string[] }) => Promise<PortfolioGroup>;
    ondelete: (id: string) => Promise<void>;
    /** Opens white-label settings for a group; omitted where they are unavailable. */
    onbrand?: (id: string) => void;
  } = $props();

  const filters = $derived(portfolioFilters(sites, portfolio));
  const selectedGroup = $derived(
    filter.startsWith('group:') ? portfolio.groups.find((group) => `group:${group.id}` === filter) : undefined
  );

  let editing = $state<{ id?: string; name: string; siteIds: string[] } | null>(null);
  let busy = $state(false);
  let message = $state('');

  function startNew() {
    message = '';
    editing = { name: '', siteIds: [] };
  }
  function visibleIds(ids: string[]) {
    const visible = new Set(sites.map((site) => site.id));
    return ids.filter((id) => visible.has(id));
  }
  function startEdit(group: PortfolioGroup) {
    message = '';
    editing = { id: group.id, name: group.name, siteIds: visibleIds(group.siteIds) };
  }
  function toggle(id: string, checked: boolean) {
    if (!editing) return;
    editing.siteIds = checked ? [...editing.siteIds, id] : editing.siteIds.filter((item) => item !== id);
  }
  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!editing || busy) return;
    busy = true;
    message = '';
    try {
      // Polling can remove a membership while the form is open.
      await onsave({ ...editing, name: editing.name.trim(), siteIds: visibleIds(editing.siteIds) });
      editing = null;
    } catch (reason) {
      message = reason instanceof Error ? reason.message : 'Could not save the group.';
    } finally {
      busy = false;
    }
  }
  async function remove(group: PortfolioGroup) {
    if (busy || !confirm(`Delete the “${group.name}” group? Its sites stay in your workspace.`)) return;
    busy = true;
    message = '';
    try {
      await ondelete(group.id);
    } catch (reason) {
      message = reason instanceof Error ? reason.message : 'Could not delete the group.';
    } finally {
      busy = false;
    }
  }
</script>

<div class="portfolio-controls">
  <label class="sort-picker"
    ><span>Show</span><select
      disabled={busy || !!editing}
      value={filter}
      onchange={(event) => onfilter(event.currentTarget.value as PortfolioFilter)}
      aria-label="Portfolio filter"
    >
      {#each filters as option (option.value)}
        <option value={option.value}>{option.label} ({option.count})</option>
      {/each}
    </select></label
  >
  {#if selectedGroup}
    {@const group = selectedGroup}
    <button type="button" disabled={busy || !!editing} class="icon-button" onclick={() => startEdit(group)} aria-label={`Edit group ${group.name}`}
      ><Pencil size={15} /></button
    >
    <button type="button" disabled={busy || !!editing} class="icon-button" onclick={() => void remove(group)} aria-label={`Delete group ${group.name}`}
      ><Trash2 size={15} /></button
    >
    {#if onbrand}
      <button type="button" disabled={busy || !!editing} class="secondary" onclick={() => onbrand(group.id)}
        ><Palette size={15} aria-hidden="true" /> Client branding</button
      >
    {/if}
  {/if}
  <button type="button" class="secondary" disabled={busy || !!editing} onclick={startNew}><FolderPlus size={15} aria-hidden="true" /> New group</button>
</div>
{#if message && !editing}<p class="alert" role="alert">{message}</p>{/if}

{#if editing}
  <form class="portfolio-editor" onsubmit={save} aria-label={editing.id ? 'Edit group' : 'New group'}>
    <label>Group name<input disabled={busy} bind:value={editing.name} required maxlength="80" placeholder="Clients" /></label>
    <fieldset disabled={busy}>
      <legend>Sites</legend>
      {#each sites as site (site.id)}
        <label class="portfolio-site"
          ><input
            type="checkbox"
            checked={editing.siteIds.includes(site.id)}
            onchange={(event) => toggle(site.id, event.currentTarget.checked)}
          />{site.name} <small>{site.domain}</small></label
        >
      {/each}
    </fieldset>
    {#if message}<p class="alert" role="alert">{message}</p>{/if}
    <div class="modal-actions">
      <button type="button" class="secondary" disabled={busy} onclick={() => { editing = null; message = ''; }}>Cancel</button>
      <button class="primary" disabled={busy}>{editing.id ? 'Save group' : 'Create group'}</button>
    </div>
  </form>
{/if}
