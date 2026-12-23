<script lang="ts">
  import type { Site } from '#lib/api.ts';

  let { site, save }: { site: Site; save: (paths: string[]) => Promise<void> } = $props();

  let text = $state('');
  // Owners and admins manage the site; viewers see the list read-only.
  const canEdit = $derived(site.canManageKeys !== false);
  let saving = $state(false);
  let error = $state('');
  let saved = $state('');

  const enabled = $derived(site.heatmapPaths ?? []);
  // Reset the draft only when the site or its saved pages change.
  const persisted = $derived(`${site.id}|${enabled.join('\n')}`);
  $effect(() => {
    text = persisted.slice(persisted.indexOf('|') + 1);
  });

  async function apply(paths: string[], message: string) {
    saving = true;
    error = '';
    saved = '';
    try {
      await save(paths);
      saved = message;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not save heatmap pages.';
    } finally {
      saving = false;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const paths = text.split(/\s+/).filter(Boolean);
    const bare = (path: string) => path.replace(/(?<=.)\/+$/, '');
    const removed = enabled.filter((page) => !paths.map(bare).includes(page));
    if (removed.length && !confirm(`Delete the heatmap data of ${removed.join(', ')}? This cannot be undone.`)) return;
    await apply(paths, 'Heatmap pages saved.');
  }

  async function turnOff() {
    if (!confirm('Turn off heatmaps and delete all of their data for this site? This cannot be undone.')) return;
    await apply([], 'Heatmaps are off and their data is deleted.');
  }
</script>

<form class="panel settings-card heatmap-settings" onsubmit={submit}>
  <p class="eyebrow">Heatmaps</p>
  <h2>Aggregate heatmaps for public pages</h2>
  <p class="muted">
    Off unless you list pages here <em>and</em> in the tracker script. A sample of page views adds coarse
    click areas and scroll depth to daily counts: no recordings, page content, form fields or
    visitor identifiers. Only list pages anyone can open without signing in.
  </p>
  <label>
    <span>Public pages, one exact path per line</span>
    <textarea rows="3" bind:value={text} placeholder="/&#10;/pricing" spellcheck="false" disabled={saving || !canEdit}></textarea>
  </label>
  {#if enabled.length}
    <p class="muted">
      Add this to the tracker’s <code>&lt;script&gt;</code> tag (the sample is a share of page views, from 0 to 1):
    </p>
    <code class="snippet">{`data-heatmap-pages="${enabled.join(',')}" data-heatmap-sample="0.1"`}</code>
  {/if}
  {#if !canEdit}<p class="muted">Only the site's owners and admins can change these.</p>{/if}
  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if saved}<div class="success-message" role="status">{saved}</div>{/if}
  <div class="actions">
    <button class="primary" type="submit" disabled={saving || !canEdit}>{saving ? 'Saving…' : 'Save heatmap pages'}</button>
    {#if canEdit && enabled.length}
      <button class="secondary" type="button" disabled={saving} onclick={turnOff}>Turn off and delete data</button>
    {/if}
  </div>
</form>

<style>
  .heatmap-settings {
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .heatmap-settings .eyebrow,
  .heatmap-settings h2,
  .heatmap-settings p {
    margin: 0;
  }
  .heatmap-settings label {
    display: grid;
    gap: 6px;
    font-size: 11px;
    font-weight: 700;
  }
  .heatmap-settings textarea {
    font: inherit;
    font-family: var(--mono, ui-monospace, monospace);
    font-size: 12px;
    resize: vertical;
  }
  .snippet { overflow-wrap: anywhere; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
