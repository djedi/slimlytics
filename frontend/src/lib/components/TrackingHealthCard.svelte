<script lang="ts">
  import type { CollectionHealth, InstallationReport } from '#lib/api.ts';
  import { cadenceHeadline, cadenceTone, checkLabels, checkTally, sortChecks, validCheckPath } from '#lib/tracking-health.ts';

  let { health, domain, check }: {
    health: CollectionHealth | null;
    domain: string;
    /** Runs the server-side installation check for a path on the site's domain. */
    check: (path?: string) => Promise<InstallationReport>;
  } = $props();

  let path = $state('');
  let busy = $state(false);
  let error = $state('');
  let report = $state<InstallationReport | null>(null);

  // A fresh check also carries the latest cadence.
  let checkedHealth = $state.raw<CollectionHealth | null>(null);
  const cadence = $derived(checkedHealth === health && report ? report.cadence : health?.cadence);
  const lastEvent = $derived(cadence?.lastEventAt ?? health?.lastAcceptedAt ?? null);

  async function run(event: SubmitEvent) {
    event.preventDefault();
    error = '';
    report = null;
    checkedHealth = health;
    const value = path.trim();
    if (!validCheckPath(value)) {
      error = `Enter a path on ${domain}, such as /pricing.`;
      return;
    }
    busy = true;
    try {
      report = await check(value || undefined);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'The installation check failed.';
    } finally {
      busy = false;
    }
  }
</script>

<div class="panel settings-card tracking-health" data-tone={cadenceTone(cadence)}>
  <p class="eyebrow">Collection</p>
  <h2>{cadenceHeadline(cadence)}</h2>
  {#if cadence}<p class="muted cadence-summary">{cadence.summary}</p>{/if}
  <dl>
    <div>
      <dt>Last event</dt>
      <dd>{lastEvent ? new Date(lastEvent).toLocaleString() : 'Never'}</dd>
    </div>
    {#if cadence?.typicalGapMinutes != null}
      <div>
        <dt>Usual gap</dt>
        <dd>{cadence.typicalGapMinutes < 1 ? 'under a minute' : `${cadence.typicalGapMinutes.toLocaleString()} min`}</dd>
      </div>
    {/if}
    <div>
      <dt>Accepted</dt>
      <dd>{health?.acceptedTotal.toLocaleString() ?? 0}</dd>
    </div>
    <div>
      <dt>Rejected</dt>
      <dd>{health?.rejectedTotal.toLocaleString() ?? 0}</dd>
    </div>
    <div>
      <dt>Tracker</dt>
      <dd>{health?.lastTrackerVersion ?? 'Unknown'}</dd>
    </div>
    {#if health?.lastRejectionCode}
      <div>
        <dt>Last rejection</dt>
        <dd><code>{health.lastRejectionCode}</code></dd>
      </div>
    {/if}
  </dl>
  {#if cadence?.remedies.length}
    <h3>What to do</h3>
    <ul class="remedies">
      {#each cadence.remedies as remedy (remedy)}<li>{remedy}</li>{/each}
    </ul>
  {/if}

  <form class="install-check" onsubmit={run}>
    <label>Page to check
      <input bind:value={path} placeholder="/" autocomplete="off" spellcheck="false" aria-describedby="install-check-help" />
    </label>
    <button class="secondary" type="submit" disabled={busy}>{busy ? 'Checking…' : 'Check installation'}</button>
    <p id="install-check-help" class="field-help">
      Slimlytics fetches this page on {domain} and its first-party routes. It only contacts {domain} (or its www. form) on public addresses and does not follow redirects elsewhere.
    </p>
  </form>
  {#if error}<p class="alert" role="alert">{error}</p>{/if}
  {#if report}
    <p class="muted" role="status">
      Checked {new Date(report.checkedAt).toLocaleString()}: <strong>{checkTally(report.checks)}</strong>
      {#if report.finalUrl} for <span class="checked-url">{report.finalUrl}</span>{/if}
    </p>
    <ul class="checks">
      {#each sortChecks(report.checks) as item (item.id)}
        <li class="check" data-status={item.status} aria-label={`${checkLabels[item.id] ?? item.id} check: ${item.status}`}>
          <span class="badge">{item.status}</span>
          <div>
            <strong>{checkLabels[item.id] ?? item.id}</strong>
            <p>{item.summary}</p>
            {#if item.remedy}<p class="remedy">{item.remedy}</p>{/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .tracking-health[data-tone='ok'] h2 { color: var(--success, #15803d); }
  .tracking-health[data-tone='warn'] h2 { color: var(--warning, #b45309); }
  .tracking-health[data-tone='danger'] h2 { color: var(--danger, #b91c1c); }
  .cadence-summary { margin-top: 0; }
  h3 { font-size: 0.95rem; margin: 1rem 0 0.25rem; }
  .remedies { margin: 0; padding-left: 1.2rem; }
  .install-check { display: flex; flex-wrap: wrap; gap: 0.5rem; align-items: flex-end; margin-top: 1rem; }
  .install-check label { flex: 1 1 12rem; }
  .install-check .field-help { flex-basis: 100%; margin: 0; }
  .checks { list-style: none; margin: 0.75rem 0 0; padding: 0; display: grid; gap: 0.5rem; }
  .check { display: flex; gap: 0.6rem; align-items: flex-start; }
  .check p { margin: 0.15rem 0 0; }
  .check .remedy { font-weight: 500; }
  .badge { min-width: 3.2rem; text-align: center; border-radius: 999px; padding: 0.1rem 0.45rem; font-size: 0.75rem; text-transform: uppercase; background: var(--surface-muted, #eef0f3); }
  .check[data-status='pass'] .badge { background: #dcfce7; color: #166534; }
  .check[data-status='warn'] .badge { background: #fef3c7; color: #92400e; }
  .check[data-status='fail'] .badge { background: #fee2e2; color: #991b1b; }
  .checked-url { word-break: break-all; }
</style>
