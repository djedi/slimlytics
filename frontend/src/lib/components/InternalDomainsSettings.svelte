<script lang="ts">
  import type { Site } from '#lib/api.ts';

  let { site, save }: { site: Site; save: (domains: string[]) => Promise<void> } = $props();

  let text = $state('');
  // Owners and admins manage the site; viewers see the list read-only.
  const canEdit = $derived(site.canManageKeys !== false);
  let saving = $state(false);
  let error = $state('');
  let saved = $state(false);

  // Reset the draft only when the site or its saved domains change, so saving another
  // setting does not discard unsaved edits.
  const persisted = $derived(`${site.id}|${(site.internalDomains ?? []).join('\n')}`);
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
          .split(/[\s,]+/)
          .map((value) => value.trim())
          .filter(Boolean)
      );
      saved = true;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Could not save internal domains.';
    } finally {
      saving = false;
    }
  }
</script>

<form class="panel settings-card internal-domains" onsubmit={submit}>
  <p class="eyebrow">Internal referrers</p>
  <h2>Count as navigation within the site</h2>
  <p class="muted">
    Visits referred by {site.domain} and its subdomains are always grouped as <code>(internal)</code> in referrer and source
    reports. Add other hosts that belong to the same journey, such as an app domain or a payment provider's return page.
  </p>
  <label>
    <span>Extra domains, one per line</span>
    <textarea
      rows="3"
      bind:value={text}
      placeholder="app.example.com&#10;checkout.stripe.com"
      spellcheck="false"
      disabled={saving || !canEdit}
    ></textarea>
  </label>
  {#if !canEdit}<p class="muted">Only the site's owners and admins can change these.</p>{/if}
  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if saved}<div class="success-message" role="status">Internal domains saved.</div>{/if}
  <button class="primary" type="submit" disabled={saving || !canEdit}>{saving ? 'Saving…' : 'Save internal domains'}</button>
</form>

<style>
  .internal-domains {
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .internal-domains .eyebrow,
  .internal-domains h2,
  .internal-domains p {
    margin: 0;
  }
  .internal-domains label {
    display: grid;
    gap: 6px;
    font-size: 11px;
    font-weight: 700;
  }
  .internal-domains textarea {
    font: inherit;
    font-family: var(--mono, ui-monospace, monospace);
    font-size: 12px;
    resize: vertical;
  }
</style>
