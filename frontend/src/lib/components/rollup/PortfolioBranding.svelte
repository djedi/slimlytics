<script lang="ts">
  // White-label settings for one portfolio (#161): how it looks to that client, what the client
  // may see, and branded email reports. See docs/WHITE_LABEL.md.
  import { untrack } from 'svelte';
  import type { ApiClient } from '#lib/api.ts';
  import {
    BRAND_TEMPLATES,
    logoProblem,
    safeAccent,
    safeLogo,
    type BrandTemplate,
    type PortfolioBrand
  } from '#lib/branding.ts';
  import {
    CADENCE_LABEL,
    WEEKDAYS,
    browserTimeZone,
    describeSchedule,
    hourLabel,
    type BriefingCadence,
    type BriefingInput,
    type BriefingSubscription,
    type ClientReportPreview,
    type ClientReportSettings
  } from '#lib/briefings.ts';
  import type { PortfolioGroup } from '#lib/portfolio.ts';

  let {
    group,
    api,
    onchange,
    onclose
  }: {
    group: PortfolioGroup;
    api: ApiClient;
    /** The branding was saved or removed, so lists that offer it should refresh. */
    onchange: () => void;
    onclose: () => void;
  } = $props();

  let brand = $state<PortfolioBrand | null>(null);
  let reports = $state<ClientReportSettings | null>(null);
  let preview = $state<ClientReportPreview | null>(null);
  let ready = $state(false);
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');

  let displayName = $state('');
  let useAccent = $state(false);
  let accentColor = $state('#2563eb');
  let footer = $state('');
  let template = $state<BrandTemplate>('overview');
  let attribution = $state(true);

  const hours = Array.from({ length: 24 }, (_, hour) => hour);
  const logo = $derived(safeLogo(brand?.logo));

  function show(next: PortfolioBrand | null) {
    brand = next;
    displayName = next?.displayName ?? '';
    useAccent = Boolean(safeAccent(next?.accentColor));
    accentColor = safeAccent(next?.accentColor) ?? '#2563eb';
    footer = next?.footer ?? '';
    template = next?.template ?? 'overview';
    attribution = next?.attribution ?? true;
  }

  async function run(work: () => Promise<void>, fallback: string) {
    if (busy) return;
    busy = true;
    error = notice = '';
    try {
      await work();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : fallback;
    } finally {
      busy = false;
    }
  }

  // Background refreshes replace the group object; only a different portfolio may reset the form.
  const groupId = $derived(group.id);
  $effect(() => {
    const id = groupId;
    let current = true;
    ready = false;
    preview = null;
    error = notice = '';
    void (async () => {
      try {
        const client = untrack(() => api);
        const [loaded, settings] = await Promise.all([client.portfolioBrand(id), client.clientReports(id)]);
        if (!current) return;
        show(loaded);
        reports = settings;
        ready = true;
      } catch (reason) {
        if (current) error = reason instanceof Error ? reason.message : 'Could not load the branding.';
      }
    })();
    return () => (current = false);
  });

  function save(event: SubmitEvent) {
    event.preventDefault();
    void run(async () => {
      show(
        await api.savePortfolioBrand(group.id, {
          displayName: displayName.trim(),
          accentColor: useAccent ? accentColor : '',
          footer: footer.trim(),
          template,
          attribution
        })
      );
      preview = null;
      notice = 'Branding saved.';
      onchange();
    }, 'Could not save the branding.');
  }

  function remove() {
    if (!confirm(`Remove the branding for “${group.name}”? Its links stay active without branding, and its client reports stop.`)) return;
    void run(async () => {
      await api.deletePortfolioBrand(group.id);
      show(null);
      preview = null;
      notice = 'Branding removed.';
      onchange();
      reports = await api.clientReports(group.id);
    }, 'Could not remove the branding.');
  }

  function upload(event: Event & { currentTarget: HTMLInputElement }) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    if (!file) return;
    notice = '';
    error = logoProblem(file);
    if (error) return;
    void run(async () => {
      // Only the logo changed: unsaved edits in the form stay as they are.
      brand = await api.savePortfolioLogo(group.id, file);
      input.value = '';
      preview = null;
      notice = 'Logo saved.';
    }, 'Could not upload the logo.');
  }

  function removeLogo() {
    void run(async () => {
      brand = await api.deletePortfolioLogo(group.id);
      preview = null;
      notice = 'Logo removed.';
    }, 'Could not remove the logo.');
  }

  function saveReport(sub: BriefingSubscription, changes: BriefingInput) {
    const input: BriefingInput = { ...changes };
    if (changes.enabled && !sub.enabled && !sub.nextRunAt && sub.timezone === 'UTC') input.timezone = browserTimeZone();
    void run(async () => {
      try {
        const saved = await api.saveClientReport(group.id, sub.cadence, input);
        if (reports) {
          reports.subscriptions = reports.subscriptions.map((s) => (s.cadence === sub.cadence ? { ...s, ...saved } : s));
        }
        notice = `${CADENCE_LABEL[sub.cadence]} ${saved.enabled ? 'on' : 'off'}.`;
      } catch (reason) {
        // Put the controls back to what is actually stored.
        reports = await api.clientReports(group.id).catch(() => reports);
        throw reason;
      }
    }, 'Could not save the report.');
  }

  function showPreview(cadence: BriefingCadence) {
    void run(async () => {
      preview = await api.previewClientReport(group.id, cadence);
    }, 'Could not build a preview.');
  }
</script>

<section class="panel portfolio-branding" aria-labelledby="portfolio-branding-title">
  <header>
    <div>
      <p class="eyebrow">White label</p>
      <h3 id="portfolio-branding-title">Client branding for {group.name}</h3>
    </div>
    <button type="button" class="secondary" onclick={onclose}>Close</button>
  </header>
  <p class="muted">
    Used only for sites in this portfolio: on share links you brand, on PDF reports, and in this portfolio’s email reports.
  </p>

  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}

  {#if !ready}
    {#if !error}<p class="muted">Loading branding…</p>{/if}
  {:else}
    <form onsubmit={save}>
      <label><span>Brand name</span><input type="text" bind:value={displayName} required maxlength="60" disabled={busy} /></label>
      <label><span>Footer (optional)</span><input type="text" bind:value={footer} maxlength="160" disabled={busy} placeholder="Prepared by your agency" /></label>
      <label>
        <span>Client template</span>
        <select bind:value={template} disabled={busy}>
          {#each BRAND_TEMPLATES as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
        </select>
      </label>
      <p class="muted hint">
        {BRAND_TEMPLATES.find((t) => t.key === template)?.hint} Choosing a narrower template permanently removes the other metrics from
        links that already use this branding.
      </p>
      <div class="inline">
        <label class="check"><input type="checkbox" bind:checked={useAccent} disabled={busy} />Accent color</label>
        {#if useAccent}<input type="color" bind:value={accentColor} disabled={busy} aria-label="Choose accent color" />{/if}
      </div>
      <label class="check"><input type="checkbox" bind:checked={attribution} disabled={busy} />Mention Slimlytics to this client</label>
      <div class="inline">
        <button class="primary" type="submit" disabled={busy || !displayName.trim()}>Save branding</button>
        {#if brand}<button type="button" class="secondary" disabled={busy} onclick={remove}>Remove branding</button>{/if}
      </div>
    </form>

    {#if brand}
      <div class="block">
        <label><span>Logo (PNG or JPEG, up to 128 KB)</span><input type="file" accept="image/png,image/jpeg" disabled={busy} onchange={upload} /></label>
        {#if logo}
          <div class="inline">
            <img class="logo" src={logo} alt={`Current logo of ${brand.displayName}`} />
            <button type="button" class="secondary" disabled={busy} onclick={removeLogo}>Remove logo</button>
          </div>
        {/if}
      </div>

      {#if reports}
        <div class="block">
          <h4>Email reports</h4>
          <p class="muted hint">
            Sent only to your own address{reports.email ? ` (${reports.email})` : ''}, ready to review and forward. Remove the unsubscribe
            line first: anyone who has it can turn the report off.
          </p>
          {#if !reports.emailAvailable}
            <p class="muted">This server is not set up to send email. You can still preview the reports.</p>
          {:else if !reports.emailVerified}
            <p class="muted">Verify your address under <a href="/account">Account → Email reports</a> before turning these on.</p>
          {/if}
          {#each reports.subscriptions as sub (sub.cadence)}
            {@const name = CADENCE_LABEL[sub.cadence]}
            <div class="inline">
              <label class="check">
                <input
                  type="checkbox"
                  checked={sub.enabled}
                  disabled={busy || (!sub.enabled && !(reports.emailAvailable && reports.emailVerified))}
                  onchange={(event) => saveReport(sub, { enabled: event.currentTarget.checked })}
                />{name}
              </label>
              {#if sub.enabled}
                {#if sub.cadence === 'weekly'}
                  <select
                    aria-label={`Day for ${name.toLowerCase()}`}
                    value={sub.weekday}
                    disabled={busy}
                    onchange={(event) => saveReport(sub, { weekday: Number(event.currentTarget.value) })}
                  >
                    {#each WEEKDAYS as day, index (day)}<option value={index + 1}>{day}</option>{/each}
                  </select>
                {/if}
                <select
                  aria-label={`Time for ${name.toLowerCase()}`}
                  value={sub.sendHour}
                  disabled={busy}
                  onchange={(event) => saveReport(sub, { sendHour: Number(event.currentTarget.value) })}
                >
                  {#each hours as hour (hour)}<option value={hour}>{hourLabel(hour)}</option>{/each}
                </select>
                <small class="muted">{describeSchedule(sub)}</small>
              {/if}
              <button type="button" class="secondary" disabled={busy} onclick={() => showPreview(sub.cadence)}>Preview {name.toLowerCase()}</button>
            </div>
          {/each}
          {#if preview}
            <p><strong>{preview.subject}</strong></p>
            <!-- An empty sandbox: no scripts, forms, navigation or access to this page. -->
            <iframe title="Client email preview" sandbox="" srcdoc={preview.html}></iframe>
          {/if}
        </div>
      {/if}
    {/if}
  {/if}
</section>

<style>
  .portfolio-branding {
    order: 1;
    flex: 1 0 100%;
    box-sizing: border-box;
    min-width: 0;
    margin: 0 0 14px;
  }
  .portfolio-branding,
  form,
  .block {
    display: grid;
    gap: 12px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
  }
  h3,
  h4,
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .block {
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  label {
    display: grid;
    gap: 6px;
    font-size: 12px;
    font-weight: 700;
  }
  label.check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 500;
  }
  input[type='text'],
  select {
    min-height: 36px;
    max-width: 100%;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 0 10px;
    background: var(--surface);
    color: var(--text);
  }
  .inline {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .hint {
    font-size: 12px;
  }
  .logo {
    max-width: 200px;
    max-height: 56px;
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: #fff;
  }
  iframe {
    width: 100%;
    height: 480px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: #fff;
  }
</style>
