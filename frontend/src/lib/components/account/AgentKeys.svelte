<script lang="ts">
  import { Ban, History, KeyRound } from '@lucide/svelte';
  import type { ApiClient } from '#lib/api.ts';
  import { formatDate, formatDateTime } from '#lib/account.ts';
  import {
    OUTCOME_LABELS,
    SCOPE_LABELS,
    agentKeyInput,
    describeScopes,
    describeSites,
    emptyKeyDraft,
    validateKeyDraft,
    type AgentKey,
    type AgentKeyActivity,
    type AgentKeyDraft
  } from '#lib/agentKeys.ts';

  let { api, sites }: { api: ApiClient; sites: { id: string; name: string }[] } = $props();

  let keys = $state<AgentKey[]>([]);
  let loaded = $state(false);
  let draft = $state<AgentKeyDraft>(emptyKeyDraft());
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  // Shown once after creation; never stored in the browser.
  let secret = $state('');
  let activity = $state<AgentKeyActivity | null>(null);

  $effect(() => {
    void load();
  });

  async function load() {
    try {
      keys = await api.agentKeys();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not load agent keys.';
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

  function create(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    const problem = validateKeyDraft(draft);
    if (problem) {
      error = problem;
      notice = '';
      return;
    }
    void run(async () => {
      const created = await api.createAgentKey(agentKeyInput(draft));
      secret = created.token;
      keys = [{ ...created, token: undefined } as AgentKey, ...keys];
      draft = emptyKeyDraft();
      notice = `${created.name} created. Copy the key now; it is not shown again.`;
    });
  }

  const showActivity = (key: AgentKey) =>
    run(async () => {
      activity = await api.agentKeyActivity(key.id);
    });

  const revoke = (key: AgentKey) => {
    if (!confirm(`Revoke ${key.name}? Agents using it lose access immediately.`)) return;
    return run(async () => {
      await api.revokeAgentKey(key.id);
      secret = '';
      keys = keys.filter((k) => k.id !== key.id);
      if (activity?.tokenId === key.id) activity = null;
      notice = `${key.name} revoked. Its activity history is kept.`;
    });
  };

  const toggle = <T,>(list: T[], value: T, on: boolean) => (on ? [...list.filter((v) => v !== value), value] : list.filter((v) => v !== value));
  const checked = (event: Event) => (event.currentTarget as HTMLInputElement).checked;
  const siteName = (id: string | null) => (id ? (sites.find((s) => s.id === id)?.name ?? 'Another site') : '—');
</script>

<section class="console-card" aria-labelledby="agent-keys-title">
  <div class="console-card-head">
    <div>
      <h2 id="agent-keys-title">Agent keys</h2>
      <p class="card-intro">
        Keys let AI agents, MCP clients and scripts use Slimlytics for you. New keys are read-only and reach only the
        sites you choose; add write permissions only when an agent needs them. Activity shows permission decisions and tool calls without argument values.
      </p>
    </div>
  </div>

  {#if error}<div class="alert" role="alert">{error}</div>{/if}
  {#if notice}<div class="console-notice" role="status">{notice}</div>{/if}
  {#if secret}
    <p class="console-empty">
      New key (shown once): <code>{secret}</code>
      <button type="button" class="secondary" onclick={() => (secret = '')}>Hide key</button>
    </p>
  {/if}

  {#if loaded && !keys.length}
    <p class="console-empty">No agent keys yet.</p>
  {:else}
    <ul class="console-list" aria-label="Agent keys">
      {#each keys as key (key.id)}
        <li>
          <span class="console-icon"><KeyRound size={17} aria-hidden="true" /></span>
          <span class="grow">
            <strong>{key.name}</strong>
            <small>{key.tokenPrefix}… · {describeScopes(key.scopes)} · {describeSites(key, sites)}</small>
            <small>
              {key.scopes.join(', ')} · Last used {key.lastUsedAt ? formatDateTime(key.lastUsedAt) : 'never'} · Expires {formatDate(key.expiresAt)}
            </small>
          </span>
          <button class="secondary" disabled={busy} onclick={() => void showActivity(key)}><History size={15} aria-hidden="true" />Activity</button>
          <button class="danger" disabled={busy} onclick={() => void revoke(key)}><Ban size={15} aria-hidden="true" />Revoke</button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if activity}
    <div class="activity">
      <p class="console-empty">
        Latest {activity.events.length} calls by {activity.name}{activity.revoked ? ' (revoked)' : ''}. Argument values,
        query strings and the key are never recorded here.
        <button type="button" class="secondary" onclick={() => (activity = null)}>Close</button>
      </p>
      {#if activity.events.length}
        <table aria-label={`Activity for ${activity.name}`}>
          <thead><tr><th>When</th><th>Action</th><th>Site</th><th>Result</th><th>Arguments</th></tr></thead>
          <tbody>
            {#each activity.events as event, index (index)}
              <tr class:denied={event.outcome === 'denied' || event.outcome === 'error'}>
                <td>{formatDateTime(event.at)}</td>
                <td><code>{event.action}</code></td>
                <td>{siteName(event.siteId)}</td>
                <td>{OUTCOME_LABELS[event.outcome] ?? event.outcome}</td>
                <td>{event.argumentKeys.join(', ') || '—'}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {:else}
        <p class="console-empty">No calls yet.</p>
      {/if}
    </div>
  {/if}

  <form class="console-form key-form" aria-label="New agent key" onsubmit={create}>
    <label for="agent-key-name">Key name<input id="agent-key-name" type="text" maxlength="100" bind:value={draft.name} /></label>
    <label for="agent-key-days"
      >Expires after (days)<input id="agent-key-days" type="number" required min="1" max="3650" bind:value={draft.expiresInDays} /></label
    >
    <fieldset>
      <legend>Sites</legend>
      {#each sites as site (site.id)}
        <label class="check">
          <input
            type="checkbox"
            disabled={draft.allSites}
            checked={draft.siteIds.includes(site.id)}
            onchange={(event) => (draft.siteIds = toggle(draft.siteIds, site.id, checked(event)))}
          />{site.name}
        </label>
      {/each}
      <label class="check">
        <input type="checkbox" bind:checked={draft.allSites} />All sites, including ones added later
      </label>
    </fieldset>
    <fieldset>
      <legend>Permissions</legend>
      {#each SCOPE_LABELS as option (option.scope)}
        <label class="check" class:write={option.write}>
          <input
            type="checkbox"
            checked={draft.scopes.includes(option.scope)}
            onchange={(event) => (draft.scopes = toggle(draft.scopes, option.scope, checked(event)))}
          />{option.label}
        </label>
      {/each}
    </fieldset>
    <button class="primary" disabled={busy || !loaded}><KeyRound size={16} aria-hidden="true" />Create key</button>
  </form>
</section>

<style>
  fieldset {
    border: 1px solid var(--line);
    border-radius: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px 16px;
    padding: 8px 12px;
  }
  .check {
    align-items: center;
    display: inline-flex;
    flex-direction: row;
    gap: 6px;
  }
  .check.write {
    color: var(--red);
  }
  .activity {
    overflow-x: auto;
  }
  table {
    border-collapse: collapse;
    font-size: 0.85rem;
    width: 100%;
  }
  th,
  td {
    border-bottom: 1px solid var(--line);
    padding: 4px 8px;
    text-align: left;
  }
  tr.denied td {
    color: var(--red);
  }
</style>
