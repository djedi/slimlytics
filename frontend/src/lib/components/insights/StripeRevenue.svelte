<script lang="ts">
  import type { StripeRevenueStatus } from '#lib/api.ts';

  let {
    load,
    onConnect,
    onDisconnect,
    apiOrigin
  }: {
    load: () => Promise<StripeRevenueStatus>;
    /** `null` issues the endpoint URL; a string stores the signing secret. */
    onConnect: (signingSecret: string | null, liveMode: boolean) => Promise<StripeRevenueStatus>;
    onDisconnect: () => Promise<StripeRevenueStatus>;
    apiOrigin: string;
  } = $props();

  let status = $state<StripeRevenueStatus | null>(null);
  let loadFailed = $state(false);
  let secret = $state('');
  let liveMode = $state(false);
  let busy = $state(false);
  let error = $state('');

  async function refresh() {
    loadFailed = false;
    try {
      status = await load();
    } catch {
      loadFailed = true;
    }
  }
  $effect(() => {
    void refresh();
  });

  const statusLabels: Record<string, string> = {
    recorded: 'Recorded',
    duplicate: 'Duplicate delivery (ignored)',
    deferred: 'Refund held until its sale arrives',
    ignored: 'Not used for revenue',
    rejected: 'Rejected'
  };

  async function begin() {
    busy = true;
    error = '';
    try {
      status = await onConnect(null, liveMode);
    } catch {
      error = 'Could not create the webhook endpoint. Please try again.';
    } finally {
      busy = false;
    }
  }

  async function saveSecret(event: SubmitEvent) {
    event.preventDefault();
    error = '';
    const value = secret.trim();
    if (!/^whsec_[A-Za-z0-9_]{10,250}$/.test(value)) {
      error = 'Paste the endpoint signing secret that starts with whsec_. Never paste an API key.';
      return;
    }
    busy = true;
    try {
      status = await onConnect(value, status?.liveMode ?? liveMode);
      secret = '';
    } catch {
      error = 'Could not save the signing secret. Please try again.';
    } finally {
      busy = false;
    }
  }

  async function disconnect() {
    if (!confirm('Disconnect Stripe? Pending refunds will be deleted and new events refused. Recorded revenue is kept.')) return;
    busy = true;
    error = '';
    try {
      status = await onDisconnect();
      secret = '';
      liveMode = false;
    } catch {
      error = 'Could not disconnect Stripe. Please try again.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="panel insight-section stripe-revenue" aria-labelledby="stripe-revenue-title">
  <div class="panel-head">
    <div>
      <h2 id="stripe-revenue-title">Stripe sales and refunds</h2>
      <p class="panel-sub">
        Optional. Slimlytics only receives signed webhooks from your Stripe account. It holds no API key, so it never
        changes subscriptions and never charges customers.
      </p>
    </div>
  </div>

  {#if loadFailed}
    <p role="alert">
      Stripe status could not be loaded.
      <button class="secondary button" onclick={() => void refresh()}>Retry</button>
    </p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}

  {#if status?.connected}
    <dl class="stripe-status">
      <dt>Mode</dt>
      <dd>{status.liveMode ? 'Live' : 'Sandbox (test mode)'}</dd>
      {#if status.canEdit}
      <dt>Webhook endpoint</dt>
      <dd><code>{`${apiOrigin}${status.webhookPath}`}</code></dd>
      <dt>Events to send</dt>
      <dd>{status.events?.join(', ')}</dd>
      {/if}
      {#if status.secretConfigured}
        <dt>Last event</dt>
        <dd>
          {#if status.lastEventAt}
            {status.lastEventType} · {new Date(status.lastEventAt).toLocaleString()} ·
            {statusLabels[status.lastStatus ?? ''] ?? status.lastStatus}
            {#if status.lastError}<br /><span class="error">{status.lastError}</span>{/if}
          {:else}
            Waiting for the first event.
          {/if}
        </dd>
      {/if}
      {#if status.pendingRefunds}
        <dt>Pending</dt>
        <dd>{status.pendingRefunds} refund{status.pendingRefunds === 1 ? '' : 's'} waiting for its sale</dd>
      {/if}
    </dl>
    {#if !status.liveMode}<p>Sandbox events are excluded from revenue reports.</p>{/if}
    <button class="secondary button" disabled={busy} onclick={() => void refresh()}>Refresh status</button>
    {#if status.canEdit}
        <form onsubmit={saveSecret}>
          {#if status.secretConfigured}
            <p>Replace the secret to correct or rotate it without changing the URL or losing pending refunds.</p>
          {:else}
          <p>
            In Stripe, open Developers → Webhooks, add an endpoint with the URL and events above, then paste its
            signing secret here. Events are refused until you do.
          </p>
          {/if}
          <label>
            Webhook signing secret
            <input type="password" autocomplete="off" spellcheck="false" bind:value={secret} />
          </label>
          <button class="button" type="submit" disabled={busy}>{status.secretConfigured ? 'Replace' : 'Save'} signing secret</button>
        </form>
      <button class="secondary button" disabled={busy} onclick={() => void disconnect()}>Disconnect</button>
    {/if}
  {:else if status}
    <p>Not connected.</p>
    {#if status.canEdit}
      <label><input type="checkbox" bind:checked={liveMode} /> Live mode (otherwise only sandbox events count)</label>
      <button class="button" disabled={busy} onclick={() => void begin()}>Connect Stripe</button>
    {/if}
  {/if}
</section>

<style>
  .stripe-status { overflow-wrap: anywhere; }
  dt { font-weight: 600; }
  dd { margin: 0 0 0.75rem; }
</style>
