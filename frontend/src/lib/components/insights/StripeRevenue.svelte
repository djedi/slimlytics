<script lang="ts">
  import type { ProviderRevenueStatus, RevenueProvider } from '#lib/api.ts';

  let {
    provider = 'stripe',
    load,
    onConnect,
    onDisconnect,
    apiOrigin
  }: {
    /** Which receive-only billing adapter this panel configures. */
    provider?: RevenueProvider;
    load: () => Promise<ProviderRevenueStatus>;
    /** `null` issues the endpoint URL; a string stores the endpoint secret. */
    onConnect: (secret: string | null, liveMode: boolean) => Promise<ProviderRevenueStatus>;
    onDisconnect: () => Promise<ProviderRevenueStatus>;
    apiOrigin: string;
  } = $props();

  const copy = {
    stripe: {
      name: 'Stripe',
      secretLabel: 'Webhook signing secret',
      secretNoun: 'signing secret',
      sandbox: 'Sandbox (test mode)',
      instructions:
        'In Stripe, open Developers → Webhooks, add an endpoint with the URL and events above, then paste its signing secret here. Events are refused until you do.',
      invalid: 'Paste the endpoint signing secret that starts with whsec_. Never paste an API key.',
      valid: (v: string) => /^whsec_[A-Za-z0-9_]{10,250}$/.test(v)
    },
    paddle: {
      name: 'Paddle',
      secretLabel: 'Notification secret key',
      secretNoun: 'secret key',
      sandbox: 'Sandbox account',
      instructions:
        'In Paddle, open Developer tools → Notifications → New destination, choose Webhook, use the URL above and select the events above, then paste the destination’s secret key here. Events are refused until you do.',
      invalid: 'Paste the notification destination secret key. Never paste a Paddle API key.',
      valid: (v: string) => !v.includes('apikey') && /^[A-Za-z0-9_]{32,256}$/.test(v)
    },
    lemonsqueezy: {
      name: 'Lemon Squeezy',
      secretLabel: 'Webhook signing secret',
      secretNoun: 'signing secret',
      sandbox: 'Test mode',
      instructions:
        'In Lemon Squeezy, open Settings → Webhooks, add a webhook with the URL above and the events above, choose a random signing secret of 16–40 characters, and paste the same secret here. Events are refused until you do.',
      invalid: 'Paste the 16–40 character webhook signing secret. Never paste a Lemon Squeezy API key.',
      valid: (v: string) => !v.startsWith('eyJ') && /^[\x21-\x7e]{16,40}$/.test(v)
    },
    revenuecat: {
      name: 'RevenueCat',
      secretLabel: 'Authorization header value',
      secretNoun: 'authorization value',
      sandbox: 'Sandbox environment',
      instructions:
        'In RevenueCat, open Project settings → Integrations → Webhooks, add a webhook with the URL above (all events, both environments), generate a random authorization header value of at least 32 characters, and paste the same value here. Events are refused until you do.',
      invalid: 'Paste the 32–256 character authorization header value. Never paste a RevenueCat API key.',
      valid: (v: string) => {
        const token = v.startsWith('Bearer ') ? v.slice(7) : v;
        return !/^(sk|atk|appl|goog|amzn|strp|rcb)_/.test(token) && /^[\x21-\x7e]{32,256}$/.test(token);
      }
    }
  } as const;
  const c = $derived(copy[provider]);

  let status = $state<ProviderRevenueStatus | null>(null);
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
    if (!c.valid(value)) {
      error = c.invalid;
      return;
    }
    busy = true;
    try {
      status = await onConnect(value, status?.liveMode ?? liveMode);
      secret = '';
    } catch {
      error = `Could not save the ${c.secretNoun}. Please try again.`;
    } finally {
      busy = false;
    }
  }

  async function disconnect() {
    if (!confirm(`Disconnect ${c.name}? Pending refunds will be deleted and new events refused. Recorded revenue is kept.`)) return;
    busy = true;
    error = '';
    try {
      status = await onDisconnect();
      secret = '';
      liveMode = false;
    } catch {
      error = `Could not disconnect ${c.name}. Please try again.`;
    } finally {
      busy = false;
    }
  }
</script>

<section class="panel insight-section provider-revenue" aria-labelledby="{provider}-revenue-title">
  <div class="panel-head">
    <div>
      <h2 id="{provider}-revenue-title">{c.name} sales and refunds</h2>
      <p class="panel-sub">
        Optional. Slimlytics only receives authenticated webhooks from your {c.name} account. It holds no API key, so it never
        changes subscriptions and never charges customers.
      </p>
    </div>
  </div>

  {#if loadFailed}
    <p role="alert">
      {c.name} status could not be loaded.
      <button class="secondary button" onclick={() => void refresh()}>Retry</button>
    </p>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}

  {#if status?.connected}
    <dl class="provider-status">
      <dt>Mode</dt>
      <dd>{status.liveMode ? 'Live' : c.sandbox}</dd>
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
            <p>Replace the {c.secretNoun} to correct or rotate it without changing the URL or losing pending refunds.</p>
          {:else}
          <p>{c.instructions}</p>
          {/if}
          <label>
            {c.secretLabel}
            <input type="password" autocomplete="off" spellcheck="false" bind:value={secret} />
          </label>
          <button class="button" type="submit" disabled={busy}>{status.secretConfigured ? 'Replace' : 'Save'} {c.secretNoun}</button>
        </form>
      <button class="secondary button" disabled={busy} onclick={() => void disconnect()}>Disconnect</button>
    {/if}
  {:else if status}
    <p>Not connected.</p>
    {#if status.canEdit}
      <label><input type="checkbox" bind:checked={liveMode} /> Live mode (otherwise only sandbox events count)</label>
      <button class="button" disabled={busy} onclick={() => void begin()}>Connect {c.name}</button>
    {/if}
  {/if}
</section>

<style>
  .provider-status { overflow-wrap: anywhere; }
  dt { font-weight: 600; }
  dd { margin: 0 0 0.75rem; }
</style>
