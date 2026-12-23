<script lang="ts">
  import { buildCampaignUrl, emptyInput, type UtmField, type UtmInput } from '#lib/utm-builder.ts';

  type Clipboard = { writeText: (text: string) => Promise<void> };
  let { initial = emptyInput(), clipboard }: { initial?: Partial<UtmInput>; clipboard?: Clipboard } = $props();

  // svelte-ignore state_referenced_locally
  let input = $state<UtmInput>({ ...emptyInput(), ...initial });
  let copied = $state('');
  const result = $derived(buildCampaignUrl(input));
  const touched = $derived(Object.values(input).some(value => value?.trim()));

  const errorFor = (field: UtmField) => (touched ? result.errors.find(error => error.field === field)?.message : undefined);

  const fields: Array<{ id: UtmField; label: string; hint: string; required?: boolean }> = [
    { id: 'url', label: 'Website URL', hint: 'The page people land on, e.g. example.com/spring', required: true },
    { id: 'source', label: 'Campaign source', hint: 'Where the link is posted: newsletter, mastodon, partner-blog', required: true },
    { id: 'medium', label: 'Campaign medium', hint: 'The kind of channel: email, social, cpc, referral', required: true },
    { id: 'campaign', label: 'Campaign name', hint: 'The promotion: spring-sale, v2-launch', required: true },
    { id: 'term', label: 'Campaign term', hint: 'Optional: paid keyword' },
    { id: 'content', label: 'Campaign content', hint: 'Optional: which link or ad variant, e.g. header-button' }
  ];

  async function copy() {
    if (!result.url) return;
    try {
      await (clipboard ?? navigator.clipboard).writeText(result.url);
      copied = 'Copied the campaign URL.';
    } catch {
      copied = 'Copying is blocked here; select the URL and copy it manually.';
    }
  }

  function reset() {
    input = emptyInput();
    copied = '';
  }
</script>

<form class="utm" onsubmit={(event) => { event.preventDefault(); copy(); }} novalidate>
  <div class="fields">
    {#each fields as field (field.id)}
      {@const error = errorFor(field.id)}
      <div class="field" class:wide={field.id === 'url'}>
        <label for="utm-{field.id}">{field.label}{#if field.required}<span aria-hidden="true"> *</span>{/if}</label>
        <input
          id="utm-{field.id}"
          type="text"
          inputmode={field.id === 'url' ? 'url' : 'text'}
          autocomplete="off"
          spellcheck="false"
          required={field.required}
          aria-invalid={error ? 'true' : undefined}
          aria-describedby="utm-{field.id}-hint{error ? ` utm-${field.id}-error` : ''}"
          bind:value={input[field.id]}
          oninput={() => (copied = '')}
        />
        <small id="utm-{field.id}-hint" class="hint">{field.hint}</small>
        {#if error}<small id="utm-{field.id}-error" class="error">{error}</small>{/if}
      </div>
    {/each}
  </div>

  {#if result.url}
    <div class="preview">
      <span class="label" id="utm-preview-label">Campaign URL preview</span>
      <code aria-labelledby="utm-preview-label">{result.url}</code>
    </div>
  {/if}
  {#if result.warnings.length}
    <ul class="warnings" aria-label="Warnings">
      {#each result.warnings as warning (warning)}<li>{warning}</li>{/each}
    </ul>
  {/if}

  <div class="actions">
    <button type="submit" class="button primary" disabled={!result.url}>Copy URL</button>
    <button type="button" class="button" onclick={reset}>Reset</button>

  </div>
  <p role="status" class="status">{copied}</p>
  <p class="hint">Built in your browser. Use only public links and campaign labels. Check the preview for private information before sharing.</p>
</form>

<style>
  .utm { display: grid; grid-template-columns: minmax(0, 1fr); gap: 1rem; max-width: 52rem; overflow-wrap: anywhere; }
  .fields { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 16rem), 1fr)); gap: 1rem; }
  .field { display: grid; gap: 0.3rem; align-content: start; }
  .wide { grid-column: 1 / -1; }
  label { font-weight: 600; }
  input { font: inherit; min-height: 2.75rem; padding: 0.6rem; border: 1px solid var(--line, #ccd); border-radius: 8px; width: 100%; box-sizing: border-box; }
  input[aria-invalid='true'] { border-color: #b42318; }
  .hint { color: var(--muted, #556); font-size: 0.9em; }
  .error { color: #9b1c1c; }
  .preview { display: grid; gap: 0.3rem; padding: 1rem; border-radius: 10px; background: var(--surface-2, #f3f4ff); }
  .label { font-weight: 600; }
  code { font-family: ui-monospace, monospace; font-size: 0.9rem; word-break: break-all; }
  .warnings { margin: 0; padding-left: 1.2rem; color: #7a3e00; }
  .actions { display: flex; gap: 0.75rem; flex-wrap: wrap; align-items: center; }
  .actions .button { min-height: 2.75rem; }
</style>
