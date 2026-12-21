<script lang="ts">
  import { Bell, RotateCw } from '@lucide/svelte';
  import type { ApiClient } from '#lib/api.ts';
  import {
    describeThreshold,
    notificationStatus,
    ruleInput,
    type AlertChannel,
    type AlertNotification,
    type AlertRule,
    type AlertRuleInput
  } from '#lib/alerts.ts';

  let { api, sites }: { api: ApiClient; sites: { id: string; name: string }[] } = $props();

  let siteId = $state('');
  let rules = $state<AlertRule[]>([]);
  let canUseWebhook = $state(false);
  let notifications = $state<AlertNotification[]>([]);
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  // Shown once, right after a webhook rule is saved; never stored in the browser.
  let secret = $state('');

  $effect(() => {
    if (!siteId && sites.length) siteId = sites[0].id;
  });
  $effect(() => {
    if (siteId) void loadRules(siteId);
  });
  $effect(() => {
    void loadNotifications();
  });

  async function loadRules(site: string) {
    rules = [];
    secret = notice = error = '';
    canUseWebhook = false;
    try {
      const list = await api.alertRules(site);
      if (site !== siteId) return;
      rules = list.rules ?? [];
      canUseWebhook = list.canUseWebhook === true;
    } catch (reason) {
      if (site === siteId) error = reason instanceof Error ? reason.message : 'Could not load alerts.';
    }
  }

  async function loadNotifications() {
    try {
      notifications = (await api.notifications()).notifications ?? [];
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not load notifications.';
    }
  }

  async function save(rule: AlertRule, changes: Partial<AlertRuleInput>) {
    const input = ruleInput(rule, changes);
    if (!input.enabled && (!canUseWebhook || !input.webhookUrl)) input.channel = 'inApp';
    if (input.channel === 'webhook' && !input.webhookUrl) {
      // Wait for a URL before saving a webhook rule.
      rules = rules.map((r) => (r.kind === rule.kind ? { ...r, channel: 'webhook' } : r));
      return;
    }
    busy = true;
    error = '';
    notice = '';
    try {
      const saved = await api.saveAlertRule(siteId, rule.kind, input);
      rules = rules.map((r) => (r.kind === rule.kind ? { ...r, ...saved } : r));
      secret = saved.signingSecret ?? '';
      notice = `${rule.label} ${saved.enabled ? 'on' : 'off'}.`;
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not save the alert.';
    } finally {
      busy = false;
    }
  }

  async function retry(n: AlertNotification) {
    busy = true;
    error = '';
    try {
      const updated = await api.retryNotification(n.id);
      notifications = notifications.map((item) => (item.id === n.id ? { ...item, ...updated } : item));
      notice = 'Delivery queued again.';
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not retry.';
    } finally {
      busy = false;
    }
  }

  const number = (event: Event) => Number((event.currentTarget as HTMLInputElement).value);
  const status = (rule: AlertRule) =>
    !rule.enabled
      ? ''
      : rule.state?.availability === 'unavailable'
        ? 'Not available for this site yet'
        : rule.state?.status === 'firing'
          ? 'Firing'
          : rule.state
            ? 'OK'
            : 'Waiting for first check';
</script>

<section class="console-card" aria-labelledby="alerts-title">
  <div class="console-card-head">
    <div>
      <h2 id="alerts-title">Alerts</h2>
      <p class="card-intro">
        Every alert is off until you turn it on, and only you receive the alerts you choose. Checks run every
        five minutes; a cooldown stops the same alert repeating, and you are told when a problem recovers.
      </p>
    </div>
    {#if sites.length > 1}
      <label class="site-pick"
        >Site
        <select bind:value={siteId} disabled={busy} aria-label="Site for alerts">
          {#each sites as site (site.id)}<option value={site.id}>{site.name}</option>{/each}
        </select>
      </label>
    {/if}
  </div>

  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if notice}<div class="console-notice" role="status">{notice}</div>{/if}
  {#if secret}
    <p class="console-empty">
      Webhook signing secret (sent as <code>x-slimlytics-signature: sha256=…</code> HMAC of the body):
      <code>{secret}</code>
    </p>
  {/if}

  {#if !sites.length}
    <p class="console-empty">Add a site to set up alerts.</p>
  {:else}
    <ul class="console-list" aria-label="Alert rules">
      {#each rules as rule (rule.kind)}
        <li class="rule">
          <label class="grow toggle">
            <input
              type="checkbox"
              checked={rule.enabled}
              disabled={busy}
              aria-label={rule.label}
              onchange={(event) => void save(rule, { enabled: (event.currentTarget as HTMLInputElement).checked })}
            />
            <span>
              <strong>{rule.label}</strong>
              {#if status(rule)}<small class:firing={rule.state?.status === 'firing'}>{status(rule)}</small>{/if}
            </span>
          </label>
          {#if rule.enabled}
            <span class="controls">
              {#if rule.unit !== 'none'}
                <label
                  >Threshold
                  <input
                    type="number"
                    min="0"
                    step="any"
                    value={rule.threshold}
                    disabled={busy}
                    aria-label={`${rule.label} threshold (${describeThreshold(rule)})`}
                    onchange={(event) => void save(rule, { threshold: number(event) })}
                  /></label
                >
              {/if}
              <label
                >Cooldown (min)
                <input
                  type="number"
                  min="0"
                  max="10080"
                  value={rule.cooldownMinutes}
                  disabled={busy}
                  onchange={(event) => void save(rule, { cooldownMinutes: number(event) })}
                /></label
              >
              <label
                >Send to
                <select
                  value={rule.channel}
                  disabled={busy}
                  onchange={(event) => void save(rule, { channel: (event.currentTarget as HTMLSelectElement).value as AlertChannel })}
                >
                  <option value="inApp">In app</option>
                  {#if canUseWebhook}<option value="webhook">Webhook</option>{/if}
                </select></label
              >
              {#if rule.channel === 'webhook'}
                <input
                  type="url"
                  placeholder="https://hooks.example.com/…"
                  value={rule.webhookUrl ?? ''}
                  disabled={busy}
                  aria-label={`${rule.label} webhook URL`}
                  onchange={(event) => void save(rule, { channel: 'webhook', webhookUrl: (event.currentTarget as HTMLInputElement).value.trim() })}
                />
              {/if}
            </span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <h3>Recent notifications</h3>
  {#if notifications.length}
    <ul class="console-list" aria-label="Recent notifications">
      {#each notifications as n (n.id)}
        <li>
          <span class="console-icon"><Bell size={17} aria-hidden="true" /></span>
          <span class="grow">
            <strong>{n.title}</strong>
            <small>{n.siteName} · {n.transition === 'recovered' ? 'Recovered' : 'Triggered'} · {notificationStatus(n)}</small>
          </span>
          {#if n.status === 'failed'}
            <button class="secondary" disabled={busy} onclick={() => void retry(n)}>
              <RotateCw size={15} aria-hidden="true" />Retry
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="console-empty">No notifications yet.</p>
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
  .firing {
    color: var(--danger, #b42318);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: end;
  }
  .controls label,
  .site-pick {
    display: flex;
    flex-direction: column;
    font-size: 0.85em;
  }
  .controls input[type='number'] {
    width: 7em;
  }
  h3 {
    margin: 18px 0 8px;
    font-size: 1em;
  }
</style>
