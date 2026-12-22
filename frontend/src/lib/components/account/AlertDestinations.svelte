<script lang="ts">
  import { KeyRound, Pause, Play, Send, Trash2, Ban } from '@lucide/svelte';
  import type { ApiClient } from '#lib/api.ts';
  import type { AlertKind } from '#lib/alerts.ts';
  import {
    DESTINATION_LABELS,
    deliveryStatus,
    destinationInput,
    destinationStatus,
    emptyDraft,
    validateDraft,
    type AlertDestination,
    type DestinationDraft,
    type DestinationKind,
    type Transition
  } from '#lib/alertDestinations.ts';

  let { api, sites: accessibleSites }: { api: ApiClient; sites: { id: string; name: string; canManageKeys?: boolean }[] } = $props();
  const sites = $derived(accessibleSites.filter((site) => site.canManageKeys));

  const KINDS: { kind: AlertKind; label: string }[] = [
    { kind: 'trafficSpike', label: 'Traffic spike' },
    { kind: 'trafficDrop', label: 'Traffic drop' },
    { kind: 'staleTracking', label: 'Tracking stopped' },
    { kind: 'firstVisitor', label: 'First visitor' },
    { kind: 'firstConversion', label: 'First conversion' },
    { kind: 'revenueMilestone', label: 'Revenue milestone' },
    { kind: 'botSpike', label: 'Bot spike' },
    { kind: 'rankingDrop', label: 'Ranking drop' },
    { kind: 'googleAuthFailure', label: 'Google connection' },
    { kind: 'bingAuthFailure', label: 'Bing connection' },
    { kind: 'newReferrer', label: 'New referrer' },
    { kind: 'notFoundSpike', label: '404 spike' }
  ];

  let destinations = $state<AlertDestination[]>([]);
  let limit = $state(20);
  let loaded = $state(false);
  let draft = $state<DestinationDraft>(emptyDraft());
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  // Shown once after a webhook is created or its secret rotated; never stored in the browser.
  let secret = $state('');

  $effect(() => {
    void load();
  });

  async function load() {
    try {
      const list = await api.alertDestinations();
      destinations = list.destinations ?? [];
      limit = list.limit ?? 20;
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not load destinations.';
    } finally {
      loaded = true;
    }
  }

  async function run(action: () => Promise<void>) {
    busy = true;
    error = notice = '';
    try {
      await action();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Something went wrong.';
    } finally {
      busy = false;
    }
  }

  const replace = (updated: AlertDestination) =>
    (destinations = destinations.map((d) => (d.id === updated.id ? { ...d, ...updated, signingSecret: undefined } : d)));

  function add(event: SubmitEvent) {
    event.preventDefault();
    if (!loaded || busy) return;
    const problem = validateDraft(draft);
    if (problem) {
      error = problem;
      notice = '';
      return;
    }
    void run(async () => {
      const created = await api.createAlertDestination(destinationInput(draft));
      secret = created.signingSecret ?? '';
      destinations = [...destinations, { ...created, signingSecret: undefined }];
      // Drop the credential from memory as soon as it is saved.
      draft = { ...emptyDraft(), kind: draft.kind };
      notice = `${created.name} added. Send a test to check it.`;
    });
  }

  const test = (d: AlertDestination) =>
    run(async () => {
      await api.testAlertDestination(d.id);
      notice = `Test queued for ${d.name}; it is sent within a minute.`;
    });
  const setEnabled = (d: AlertDestination, enabled: boolean) =>
    run(async () => {
      replace(await api.updateAlertDestination(d.id, { enabled }));
      notice = `${d.name} ${enabled ? 'resumed' : 'paused'}.`;
    });
  const rotate = (d: AlertDestination) =>
    run(async () => {
      const updated = await api.rotateAlertDestinationSecret(d.id);
      secret = updated.signingSecret ?? '';
      replace(updated);
      notice = `New signing secret for ${d.name}. The old one stops working now.`;
    });
  const revoke = (d: AlertDestination) => {
    if (!confirm(`Revoke ${d.name}? Its credential is erased and it can never send again.`)) return;
    return run(async () => {
      replace(await api.revokeAlertDestination(d.id));
      secret = '';
      notice = `${d.name} revoked.`;
    });
  };
  const remove = (d: AlertDestination) => {
    if (!confirm(`Delete ${d.name} and its delivery history?`)) return;
    return run(async () => {
      await api.deleteAlertDestination(d.id);
      destinations = destinations.filter((x) => x.id !== d.id);
      notice = `${d.name} deleted.`;
    });
  };

  const toggle = <T,>(list: T[], value: T, on: boolean) => (on ? [...list.filter((v) => v !== value), value] : list.filter((v) => v !== value));
  const checked = (event: Event) => (event.currentTarget as HTMLInputElement).checked;
  const siteName = (id: string) => sites.find((s) => s.id === id)?.name ?? 'a site';
  const filterSummary = (d: AlertDestination) =>
    [
      d.siteIds.length ? d.siteIds.map(siteName).join(', ') : 'All sites you manage',
      d.kinds.length ? `${d.kinds.length} alert type${d.kinds.length === 1 ? '' : 's'}` : 'all alerts',
      d.transitions.length === 2 ? 'alerts and recoveries' : d.transitions[0] === 'triggered' ? 'alerts only' : 'recoveries only'
    ].join(' · ');
</script>

<section class="console-card" aria-labelledby="destinations-title">
  <div class="console-card-head">
    <div>
      <h2 id="destinations-title">Alert destinations</h2>
      <p class="card-intro">
        Also send the alerts you turned on to Slack, Discord, Telegram or your own webhook. Only alerts for sites you
        own or administer are sent, and only aggregate figures leave Slimlytics. Saved URLs and tokens are encrypted and
        never shown again.
      </p>
    </div>
  </div>

  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if notice}<div class="console-notice" role="status">{notice}</div>{/if}
  {#if secret}
    <p class="console-empty">
      Signing secret (shown once): <code>{secret}</code>
      <button type="button" class="secondary" onclick={() => (secret = '')}>Hide secret</button><br />
      Verify <code>x-slimlytics-signature: v1=…</code> as base64url HMAC-SHA256 of
      <code>{'{x-slimlytics-timestamp}.{body}'}</code>.
    </p>
  {/if}

  <button type="button" class="secondary" disabled={busy || !loaded} onclick={() => void run(load)}>Refresh deliveries</button>
  {#if loaded && !destinations.length}
    <p class="console-empty">No destinations yet.</p>
  {:else}
    <ul class="console-list" aria-label="Alert destinations">
      {#each destinations as d (d.id)}
        <li class="destination">
          <span class="grow">
            <strong>{d.name}</strong>
            <small>{DESTINATION_LABELS[d.kind]} · {d.target} · {destinationStatus(d)}</small>
            <small>{filterSummary(d)}</small>
            {#each d.recentDeliveries.slice(0, 3) as x (x.id)}
              <small class="delivery" class:failed={x.status === 'failed'}>{x.title ?? 'Alert'}: {deliveryStatus(x)}</small>
            {/each}
          </span>
          {#if d.status !== 'revoked'}
            <span class="actions">
              {#if d.status === 'active'}
                <button class="secondary" disabled={busy} onclick={() => void test(d)}><Send size={15} aria-hidden="true" />Send test</button>
                <button class="secondary" disabled={busy} onclick={() => void setEnabled(d, false)}><Pause size={15} aria-hidden="true" />Pause</button>
              {:else}
                <button class="secondary" disabled={busy} onclick={() => void setEnabled(d, true)}><Play size={15} aria-hidden="true" />Resume</button>
              {/if}
              {#if d.kind === 'webhook'}
                <button class="secondary" disabled={busy} onclick={() => void rotate(d)}><KeyRound size={15} aria-hidden="true" />Rotate secret</button>
              {/if}
              <button class="secondary" disabled={busy} onclick={() => void revoke(d)}><Ban size={15} aria-hidden="true" />Revoke</button>
            </span>
          {:else}
            <button class="secondary" disabled={busy} onclick={() => void remove(d)}><Trash2 size={15} aria-hidden="true" />Delete</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if destinations.filter((d) => d.status !== 'revoked').length < limit}
    <form class="add" onsubmit={add} autocomplete="off">
      <h3>Add a destination</h3>
      <div class="row">
        <label
          >Type
          <select
            aria-label="Destination type"
            value={draft.kind}
            disabled={busy}
            onchange={(event) => (draft = { ...emptyDraft(), name: draft.name, siteIds: draft.siteIds, kinds: draft.kinds, transitions: draft.transitions, kind: (event.currentTarget as HTMLSelectElement).value as DestinationKind })}
          >
            {#each Object.entries(DESTINATION_LABELS) as [kind, label] (kind)}<option value={kind}>{label}</option>{/each}
          </select></label
        >
        <label
          >Name
          <input aria-label="Destination name" maxlength="80" bind:value={draft.name} disabled={busy} placeholder="Team channel" /></label
        >
        {#if draft.kind === 'telegram'}
          <label
            >Bot token
            <input aria-label="Telegram bot token" type="password" bind:value={draft.botToken} disabled={busy} placeholder="123456:ABC…" /></label
          >
          <label
            >Chat id
            <input aria-label="Telegram chat id" bind:value={draft.chatId} disabled={busy} placeholder="-1001234567890 or @channel" /></label
          >
        {:else}
          <label class="grow"
            >URL
            <input
              aria-label={draft.kind === 'webhook' ? 'Webhook URL' : `${DESTINATION_LABELS[draft.kind]} webhook URL`}
              type="password"
              bind:value={draft.url}
              disabled={busy}
              placeholder={draft.kind === 'slack' ? 'https://hooks.slack.com/services/…' : draft.kind === 'discord' ? 'https://discord.com/api/webhooks/…' : 'https://hooks.example.com/…'}
            /></label
          >
        {/if}
      </div>
      <fieldset>
        <legend>Send</legend>
        {#each [['triggered', 'Alerts'], ['recovered', 'Recoveries']] as [value, label] (value)}
          <label class="check"
            ><input
              type="checkbox"
              aria-label={label}
              checked={draft.transitions.includes(value as Transition)}
              disabled={busy}
              onchange={(event) => (draft.transitions = toggle(draft.transitions, value as Transition, checked(event)))}
            />{label}</label
          >
        {/each}
      </fieldset>
      {#if sites.length}
        <fieldset>
          <legend>Sites (none ticked = all you manage)</legend>
          {#each sites as site (site.id)}
            <label class="check"
              ><input
                type="checkbox"
                aria-label={`Only ${site.name}`}
                checked={draft.siteIds.includes(site.id)}
                disabled={busy}
                onchange={(event) => (draft.siteIds = toggle(draft.siteIds, site.id, checked(event)))}
              />{site.name}</label
            >
          {/each}
        </fieldset>
      {/if}
      <fieldset>
        <legend>Alert types (none ticked = all)</legend>
        {#each KINDS as k (k.kind)}
          <label class="check"
            ><input
              type="checkbox"
              checked={draft.kinds.includes(k.kind)}
              disabled={busy}
              onchange={(event) => (draft.kinds = toggle(draft.kinds, k.kind, checked(event)))}
            />{k.label}</label
          >
        {/each}
      </fieldset>
      <button type="submit" disabled={busy || !loaded}>Add destination</button>
    </form>
  {/if}
</section>

<style>
  .destination {
    flex-wrap: wrap;
  }
  .destination .grow {
    display: flex;
    flex-direction: column;
  }
  .delivery.failed {
    color: var(--danger, #b42318);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .add {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 16px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: end;
  }
  .row label {
    display: flex;
    flex-direction: column;
    font-size: 0.85em;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    font-size: 0.85em;
  }
  legend {
    font-weight: 600;
    margin-bottom: 4px;
  }
  .check {
    display: inline-flex;
    gap: 6px;
    align-items: center;
  }
  h3 {
    margin: 0;
    font-size: 1em;
  }
  .add button[type='submit'] {
    align-self: flex-start;
  }
</style>
