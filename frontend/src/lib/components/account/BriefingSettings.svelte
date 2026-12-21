<script lang="ts">
  import { Mail, RotateCw } from '@lucide/svelte';
  import type { ApiClient } from '#lib/api.ts';
  import {
    browserTimeZone,
    CADENCE_LABEL,
    deliveryStatus,
    describeSchedule,
    hourLabel,
    WEEKDAYS,
    type BriefingCadence,
    type BriefingDelivery,
    type BriefingInput,
    type BriefingPreview,
    type BriefingSubscription
  } from '#lib/briefings.ts';

  let { api, timeZone = browserTimeZone() }: { api: ApiClient; timeZone?: string } = $props();

  let email = $state('');
  let emailVerified = $state(false);
  let code = $state('');
  let emailAvailable = $state(false);
  let aiAvailable = $state(false);
  let subscriptions = $state<BriefingSubscription[]>([]);
  let deliveries = $state<BriefingDelivery[]>([]);
  let preview = $state<BriefingPreview | null>(null);
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');

  $effect(() => {
    void load();
  });

  async function load() {
    try {
      const settings = await api.briefings();
      email = settings.email;
      emailVerified = settings.emailVerified === true;
      emailAvailable = settings.emailAvailable === true;
      aiAvailable = settings.aiAvailable === true;
      subscriptions = settings.subscriptions ?? [];
      deliveries = settings.deliveries ?? [];
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not load email reports.';
    }
  }

  async function verify(codeInput?: string) {
    busy = true;
    error = notice = '';
    try {
      emailVerified = (await api.verifyBriefingEmail(codeInput)).verified;
      notice = emailVerified ? 'Email verified. Choose which reports to receive.' : 'Check your inbox. The code expires in 15 minutes.';
      code = '';
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not verify email.';
    } finally {
      busy = false;
    }
  }

  async function save(sub: BriefingSubscription, changes: BriefingInput) {
    const input: BriefingInput = { ...changes };
    if (changes.enabled && !sub.enabled && !sub.nextRunAt && sub.timezone === 'UTC') {
      input.timezone = timeZone;
      input.sendHour = sub.sendHour;
    }
    preview = null;
    busy = true;
    error = notice = '';
    try {
      const saved = await api.saveBriefing(sub.cadence, input);
      subscriptions = subscriptions.map((s) => (s.cadence === sub.cadence ? { ...s, ...saved } : s));
      notice = `${CADENCE_LABEL[sub.cadence]} ${saved.enabled ? 'on' : 'off'}.`;
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not save.';
      await load();
    } finally {
      busy = false;
    }
  }

  async function showPreview(cadence: BriefingCadence) {
    busy = true;
    error = '';
    try {
      preview = await api.previewBriefing(cadence);
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not build a preview.';
    } finally {
      busy = false;
    }
  }

  async function retry(d: BriefingDelivery) {
    busy = true;
    error = '';
    try {
      const updated = await api.retryBriefing(d.id);
      deliveries = deliveries.map((item) => (item.id === d.id ? { ...item, ...updated, attempts: 0, lastError: null } : item));
      notice = 'Email queued again.';
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not retry.';
    } finally {
      busy = false;
    }
  }

  const checked = (event: Event) => (event.currentTarget as HTMLInputElement).checked;
  const selected = (event: Event) => Number((event.currentTarget as HTMLSelectElement).value);
  const hours = Array.from({ length: 24 }, (_, hour) => hour);
</script>

<section class="console-card" aria-labelledby="briefings-title">
  <div class="console-card-head">
    <div>
      <h2 id="briefings-title">Email reports</h2>
      <p class="card-intro">
        A short email with portfolio changes, records, tracking issues, SEO opportunities, AI referrals and one
        top action{email ? `, sent to ${email}` : ''}. Off until you turn it on; every report has an unsubscribe link.
      </p>
    </div>
  </div>

  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if notice}<div class="console-notice" role="status">{notice}</div>{/if}
  {#if emailAvailable && !emailVerified}
    <p>Verify your account email before turning on reports.</p>
    <button type="button" disabled={busy} onclick={() => void verify()}>Send verification code</button>
    <label>Verification code<input bind:value={code} inputmode="numeric" autocomplete="one-time-code" maxlength="6" /></label>
    <button type="button" disabled={busy || !/^\d{6}$/.test(code)} onclick={() => void verify(code)}>Verify email</button>
  {/if}
  {#if !emailAvailable && subscriptions.length}
    <p class="console-empty">Email delivery is not set up on this server, so reports cannot be turned on yet.</p>
  {/if}

  <ul class="console-list" aria-label="Email reports">
    {#each subscriptions as sub (sub.cadence)}
      <li class="rule">
        <label class="grow toggle">
          <input
            type="checkbox"
            checked={sub.enabled}
            disabled={busy || ((!emailAvailable || !emailVerified) && !sub.enabled)}
            aria-label={CADENCE_LABEL[sub.cadence]}
            onchange={(event) => void save(sub, { enabled: checked(event) })}
          />
          <span>
            <strong>{CADENCE_LABEL[sub.cadence]}</strong>
            {#if sub.enabled}
              <small>{describeSchedule(sub)}{sub.nextRunAt ? ` · Next: ${new Date(sub.nextRunAt).toLocaleString()}` : ''}</small>
            {/if}
          </span>
        </label>
        <span class="controls">
          {#if sub.enabled}
            {#if sub.cadence === 'weekly'}
              <label
                >Day
                <select value={sub.weekday} disabled={busy} onchange={(event) => void save(sub, { weekday: selected(event) })}>
                  {#each WEEKDAYS as day, i (day)}<option value={i + 1}>{day}</option>{/each}
                </select></label
              >
            {/if}
            <label
              >Time
              <select value={sub.sendHour} disabled={busy} onchange={(event) => void save(sub, { sendHour: selected(event) })}>
                {#each hours as hour (hour)}<option value={hour}>{hourLabel(hour)}</option>{/each}
              </select></label
            >
            {#if sub.timezone !== timeZone}
              <button class="secondary" disabled={busy} onclick={() => void save(sub, { timezone: timeZone })}>Use {timeZone}</button>
            {/if}
            {#if aiAvailable}
              <label class="toggle"
                ><input
                  type="checkbox"
                  checked={sub.aiSummary}
                  disabled={busy}
                  aria-label={`${CADENCE_LABEL[sub.cadence]} AI summary`}
                  onchange={(event) => void save(sub, { aiSummary: checked(event) })}
                />AI summary (aggregate figures only)</label
              >
            {/if}
          {/if}
          <button class="secondary" disabled={busy} aria-label={`Preview ${CADENCE_LABEL[sub.cadence].toLowerCase()}`} onclick={() => void showPreview(sub.cadence)}
            >Preview</button
          >
        </span>
      </li>
    {/each}
  </ul>

  {#if preview}
    <figure class="preview" aria-label="Email preview">
      <figcaption><strong>{preview.subject}</strong></figcaption>
      <pre>{preview.text}</pre>
      {#if aiAvailable}
        <details>
          <summary>What an AI summary would receive</summary>
          <pre>{JSON.stringify(preview.aiInput, null, 2)}</pre>
        </details>
      {/if}
    </figure>
  {/if}

  <h3>Recent emails</h3>
  {#if deliveries.length}
    <ul class="console-list" aria-label="Recent emails">
      {#each deliveries as d (d.id)}
        <li>
          <span class="console-icon"><Mail size={17} aria-hidden="true" /></span>
          <span class="grow">
            <strong>{d.subject}</strong>
            <small>{CADENCE_LABEL[d.cadence]} · {deliveryStatus(d)}{d.aiSummary ? ' · AI summary' : ''}</small>
          </span>
          {#if d.status === 'failed'}
            <button class="secondary" disabled={busy} onclick={() => void retry(d)}>
              <RotateCw size={15} aria-hidden="true" />Retry
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="console-empty">No emails sent yet.</p>
  {/if}
</section>

<style>
  .rule {
    flex-wrap: wrap;
  }
  .toggle {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .toggle span {
    display: flex;
    flex-direction: column;
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: end;
  }
  .controls label {
    display: flex;
    flex-direction: column;
    font-size: 0.85em;
  }
  .controls label.toggle {
    flex-direction: row;
  }
  .preview {
    margin: 12px 0 0;
  }
  .preview pre {
    white-space: pre-wrap;
    font-size: 0.85em;
    max-height: 420px;
    overflow: auto;
  }
  h3 {
    margin: 18px 0 8px;
    font-size: 1em;
  }
</style>
