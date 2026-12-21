<script lang="ts">
  import { ListChecks } from '@lucide/svelte';
  import type { SeoTask, SeoTaskAction, SeoTaskDetail, SeoTaskKind, SeoTaskStatus } from '#lib/api.ts';

  type Update = { action: SeoTaskAction; days?: number; note?: string };
  let {
    tasks,
    canEdit = true,
    onrefresh,
    onaction,
    loadDetail
  }: {
    tasks: SeoTask[];
    canEdit?: boolean;
    onrefresh: () => Promise<void>;
    onaction: (task: SeoTask, update: Update) => Promise<void>;
    loadDetail: (task: SeoTask) => Promise<SeoTaskDetail>;
  } = $props();

  const kinds: Record<SeoTaskKind, string> = {
    quickWin: 'Quick win',
    risingQuery: 'Rising query',
    decayingPage: 'Sustained decay',
    inactivePage: 'Inactive page',
    competingPages: 'Competing pages',
    weakLanding: 'Weak landing match'
  };
  const filters: { status: SeoTaskStatus; label: string }[] = [
    { status: 'open', label: 'Open' },
    { status: 'snoozed', label: 'Snoozed' },
    { status: 'completed', label: 'Done' },
    { status: 'dismissed', label: 'Dismissed' }
  ];
  const actionLabels: Record<string, string> = {
    created: 'Found', detected: 'Seen again', recurred: 'Found again after done', snoozed: 'Snoozed',
    dismissed: 'Dismissed', completed: 'Marked done', reopened: 'Reopened'
  };

  let filter = $state<SeoTaskStatus>('open');
  let busy = $state(false);
  let error = $state('');
  let notes = $state<Record<string, string>>({});
  let details = $state<Record<string, SeoTaskDetail | 'loading' | 'error'>>({});

  const visible = $derived(
    tasks.filter((task) => task.status === filter).sort((a, b) => b.potentialClicks - a.potentialClicks)
  );
  const count = (status: SeoTaskStatus) => tasks.filter((task) => task.status === status).length;
  const clicks = (value: number) => (value >= 10 ? Math.round(value).toLocaleString() : value.toFixed(1));
  const rate = (value: number | null) => (value === null ? '—' : value.toFixed(1));
  const day = (iso: string) =>
    new Date(iso.length === 10 ? `${iso}T00:00:00Z` : iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' });
  const label = (task: SeoTask) => {
    try {
      const url = new URL(task.subject);
      return url.pathname;
    } catch {
      return task.subject;
    }
  };

  async function run(work: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await work();
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Something went wrong.';
    } finally {
      busy = false;
    }
  }
  function act(task: SeoTask, action: SeoTaskAction, days?: number) {
    const note = notes[task.id]?.trim();
    const update: Update = { action };
    if (days) update.days = days;
    if (note) update.note = note;
    return run(async () => {
      await onaction(task, update);
      notes = { ...notes, [task.id]: '' };
      const { [task.id]: _, ...rest } = details;
      details = rest;
    });
  }
  async function toggleDetail(task: SeoTask) {
    if (details[task.id]) {
      const { [task.id]: _, ...rest } = details;
      details = rest;
      return;
    }
    details = { ...details, [task.id]: 'loading' };
    try {
      const result = await loadDetail(task);
      if (details[task.id] === 'loading') details[task.id] = result;
    } catch {
      if (details[task.id] === 'loading') details[task.id] = 'error';
    }
  }
</script>

<section class="panel seo-tasks" aria-label="SEO tasks">
  <div class="panel-head">
    <div>
      <p class="eyebrow"><ListChecks size={13} aria-hidden="true" /> Tasks</p>
      <h2>SEO tasks</h2>
    </div>
    {#if canEdit}
      <button type="button" class="secondary" disabled={busy} onclick={() => run(async () => { await onrefresh(); details = {}; })}>Update from findings</button>
    {/if}
  </div>
  <p class="muted note">
    Findings from the opportunities and landing reports, deduplicated across periods. Potential clicks are
    benchmark estimates; estimates rank work; they are not forecasts.
  </p>
  {#if error}<div class="alert" role="alert">{error}</div>{/if}

  <div class="filters" role="group" aria-label="Task status">
    {#each filters as option (option.status)}
      <button type="button" class:active={filter === option.status} aria-pressed={filter === option.status}
        onclick={() => (filter = option.status)}>{option.label} ({count(option.status)})</button>
    {/each}
  </div>

  {#if visible.length === 0}
    <div class="empty"><p>No {filter === 'completed' ? 'done' : filter} SEO tasks.</p></div>
  {:else}
    <ul class="tasks">
      {#each visible as task (task.id)}
        {@const detail = details[task.id]}
        <li>
          <div class="task-head">
            <div>
              <span class="kind">{kinds[task.kind]} · {task.source === 'google' ? 'Google' : 'Bing'}</span>
              <strong title={task.subject}>{label(task)}</strong>
            </div>
            <span class="potential" title="Benchmark estimate, not a forecast">≈{clicks(task.potentialClicks)} clicks</span>
          </div>
          <p>{task.recommendedAction}</p>
          {#if task.supportingQueries.length || task.supportingPages.length}
            <p class="support muted">
              {#if task.supportingQueries.length}Queries: {task.supportingQueries.join(', ')}{/if}
              {#if task.supportingQueries.length && task.supportingPages.length} · {/if}
              {#if task.supportingPages.length}Pages: {task.supportingPages.join(', ')}{/if}
            </p>
          {/if}
          <p class="meta muted">
            Seen in {task.occurrences} {task.occurrences === 1 ? 'period' : 'periods'}, latest ending {day(task.lastPeriodTo)}
            {#if task.status === 'snoozed' && task.snoozedUntil} · snoozed until {day(task.snoozedUntil)}{/if}
            {#if task.completedAt} · done {day(task.completedAt)}{/if}
          </p>
          <div class="actions">
            {#if canEdit && (task.status === 'open' || task.status === 'snoozed')}
              <label>Note <input maxlength="500" bind:value={notes[task.id]} placeholder="Optional" /></label>
              <button type="button" class="secondary" disabled={busy} onclick={() => act(task, 'complete')}>Mark done</button>
              <button type="button" class="secondary" disabled={busy} onclick={() => act(task, 'snooze', 30)}>Snooze 30 days</button>
              <button type="button" class="secondary" disabled={busy} onclick={() => act(task, 'dismiss')}>Dismiss</button>
            {:else if canEdit}
              <button type="button" class="secondary" disabled={busy} onclick={() => act(task, 'reopen')}>Reopen</button>
            {/if}
            <button type="button" class="link" aria-expanded={Boolean(detail)} onclick={() => toggleDetail(task)}>
              {task.status === 'completed' ? 'Follow-up' : 'History'}
            </button>
          </div>

          {#if detail === 'loading'}
            <p class="muted">Loading…</p>
          {:else if detail === 'error'}
            <p class="muted">Could not load this task.</p>
          {:else if detail}
            {#if detail.followUp}
              {@const f = detail.followUp}
              <div class="follow-up">
                <h3>Before and after marking done</h3>
                {#if f.status === 'measured' && f.change}
                  <p>
                    {rate(f.before.clicksPerDay)} → {rate(f.after.clicksPerDay)} clicks/day ·
                    {rate(f.before.impressionsPerDay)} → {rate(f.after.impressionsPerDay)} impressions/day ·
                    position {rate(f.before.position)} → {rate(f.after.position)}
                  </p>
                  <p class="muted">
                    {f.before.coveredDays} and {f.after.coveredDays} synced days, {day(f.before.from)} – {day(f.after.to)}.
                  </p>
                {:else if f.status === 'pending'}
                  <p>Compared after {f.windowDays} days of synced data following completion ({f.after.coveredDays} so far).</p>
                {:else}
                  <p>Not enough reported data for this query or page to compare both periods.</p>
                {/if}
                <p class="muted">{f.note}</p>
              </div>
            {/if}
            <ol class="history" aria-label="History">
              {#each detail.history as event, index (index)}
                <li>
                  {day(event.createdAt)} · {actionLabels[event.action] ?? event.action}
                  {#if event.periodTo} (period ending {day(event.periodTo)}){/if}
                  {#if event.note} — <span>{event.note}</span>{/if}
                </li>
              {/each}
            </ol>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .seo-tasks {
    margin-bottom: 16px;
  }
  .eyebrow {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .note {
    font-size: 13px;
    margin: 0 0 8px;
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 12px;
  }
  .filters button.active {
    font-weight: 600;
    text-decoration: underline;
  }
  .tasks {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .tasks > li {
    border-top: 1px solid var(--border, #e5e7eb);
    padding: 12px 0;
  }
  .task-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .task-head strong {
    display: block;
    overflow-wrap: anywhere;
  }
  .kind {
    font-size: 12px;
    color: var(--muted);
  }
  .potential {
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .support,
  .meta {
    font-size: 13px;
    margin: 4px 0;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 6px;
  }
  .actions label {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    font-size: 13px;
  }
  .follow-up {
    margin-top: 8px;
  }
  h3 {
    font-size: 14px;
    margin: 0 0 4px;
  }
  .history {
    font-size: 13px;
    margin: 8px 0 0;
    padding-left: 18px;
  }
</style>
