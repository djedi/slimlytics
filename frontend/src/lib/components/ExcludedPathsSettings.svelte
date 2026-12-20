<script lang="ts">
  import type { Site } from '#lib/api.ts';

  let { site, save }: { site: Site; save: (paths: string[]) => Promise<void> } = $props();

  let text = $state('');
  // Owners and admins manage the site; viewers see the list read-only.
  const canEdit = $derived(site.canManageKeys !== false);
  let saving = $state(false);
  let error = $state('');
  let saved = $state(false);

  // Reset the draft only when the site or its saved domains change, so saving another
  // setting does not discard unsaved edits.
  const persisted = $derived(`${site.id}|${(site.excludedPaths ?? []).join('\n')}`);
  $effect(() => {
    text = persisted.slice(persisted.indexOf('|') + 1);
  });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    saving = true;
    error = '';
    saved = false;
    try {
      await save(
        text
          .split(/\s+/)
          .map((value) => value.trim())
          .filter(Boolean)
      );
      saved = true;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not save excluded pages.';
    } finally {
      saving = false;
    }
  }
</script>

<form class="panel settings-card excluded-paths" onsubmit={submit}>
  <p class="eyebrow">Excluded pages</p>
  <h2>Never collect these pages</h2>
  <p class="muted">
    Events from matching paths are dropped when they arrive, such as an admin area or a signed-in app on the same domain.
    <code>*</code> matches any characters. Events already collected are kept.
  </p>
  <label>
    <span>Path patterns, one per line</span>
    <textarea
      rows="3"
      bind:value={text}
      placeholder="/admin-*&#10;/app/*"
      spellcheck="false"
      disabled={saving || !canEdit}
    ></textarea>
  </label>
  {#if !canEdit}<p class="muted">Only the site's owners and admins can change these.</p>{/if}
  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if saved}<div class="success-message" role="status">Excluded pages saved.</div>{/if}
  <button class="primary" type="submit" disabled={saving || !canEdit}>{saving ? 'Saving…' : 'Save excluded pages'}</button>
</form>

<style>
  .excluded-paths {
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .excluded-paths .eyebrow,
  .excluded-paths h2,
  .excluded-paths p {
    margin: 0;
  }
  .excluded-paths label {
    display: grid;
    gap: 6px;
    font-size: 11px;
    font-weight: 700;
  }
  .excluded-paths textarea {
    font: inherit;
    font-family: var(--mono, ui-monospace, monospace);
    font-size: 12px;
    resize: vertical;
  }
</style>
