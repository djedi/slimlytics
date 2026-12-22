<script lang="ts">
  import {
    MAX_PASTE_CHARS,
    buildReport,
    categoryLabels,
    detectVendors,
    normalizeCheckUrl,
    type DetectorReport
  } from '#lib/tracker-detector.ts';

  type Fetcher = (input: string, init?: RequestInit) => Promise<Response>;
  let { base = '/api', fetcher = (input: string, init?: RequestInit) => fetch(input, init) }: { base?: string; fetcher?: Fetcher } = $props();

  let html = $state('');
  let address = $state('');
  let busy = $state(false);
  let error = $state('');
  let report = $state<DetectorReport | null>(null);

  function checkPasted(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    report = null;
    error = '';
    if (!html.trim()) {
      error = 'Paste the page source (View Source, then copy all) first.';
      return;
    }
    if (html.length > MAX_PASTE_CHARS) {
      error = 'That source is larger than 1 MiB; paste only the <head> and the end of <body>.';
      return;
    }
    report = buildReport('browser', detectVendors(html));
  }

  async function checkUrl(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    report = null;
    error = '';
    const url = normalizeCheckUrl(address);
    if (!url) {
      error = 'Enter a public website address such as example.com/pricing. Local, private and IP addresses are not checked.';
      return;
    }
    busy = true;
    try {
      const response = await fetcher(`${base.replace(/\/$/, '')}/tools/tracker-check`, {
        method: 'POST',
        credentials: 'omit',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ url })
      });
      if (response.status === 429) {
        error = 'Too many checks right now. Wait a minute, or paste the page source below to check it in your browser.';
      } else if (!response.ok) {
        const detail = await response.json().catch(() => null);
        error = detail?.error?.message || 'That website could not be checked.';
      } else {
        report = (await response.json()) as DetectorReport;
      }
    } catch {
      error = 'The checker could not be reached. Paste the page source below to check it in your browser.';
    } finally {
      busy = false;
    }
  }
</script>

<div class="detector">
  <form class="detector-form" onsubmit={checkPasted} id="paste">
    <label for="detector-html">Page source <span class="hint">(checked in your browser, never uploaded)</span></label>
    <textarea id="detector-html" rows="6" bind:value={html} spellcheck="false" placeholder="<!doctype html>…"></textarea>
    <button type="submit" class="button primary" disabled={busy}>Check pasted HTML</button>
  </form>

  <form class="detector-form" onsubmit={checkUrl}>
    <label for="detector-url">Website address <span class="hint">(fetched once by our server, nothing stored)</span></label>
    <div class="row">
      <input id="detector-url" type="text" inputmode="url" autocomplete="off" bind:value={address} placeholder="example.com" />
      <button type="submit" class="button" disabled={busy}>{busy ? 'Checking…' : 'Check website'}</button>
    </div>
  </form>

  {#if error}<p class="detector-error" role="alert">{error}</p>{/if}

  {#if report}
    <section class="detector-report" aria-live="polite" aria-label="Tracker report">
      <h2>{report.findings.some(f => f.id === 'page') ? 'Website check failed' : report.findings.some(f => f.id === 'truncated') ? 'Partial scan' : report.vendors.length ? `${report.vendors.length} tracker${report.vendors.length === 1 ? '' : 's'} found` : 'No trackers found'}</h2>
      {#if report.finalUrl}<p class="hint">Checked {report.finalUrl}</p>{/if}
      {#if report.vendors.length}
        <ul class="vendors">
          {#each report.vendors as vendor (vendor.id)}
            <li>
              <strong>{vendor.name}</strong>
              <span class="tag">{categoryLabels[vendor.category] ?? vendor.category}</span>
              <span class="tag">{vendor.cookieless ? 'Cookieless' : 'Uses cookies/IDs'}</span>
              <code>{vendor.evidence}</code>
            </li>
          {/each}
        </ul>
      {/if}
      <h3>Installation findings</h3>
      <ul class="findings">
        {#each report.findings as finding, index (finding.id + index)}
          <li class={finding.severity}>
            <span class="severity">{finding.severity}</span>
            <span>{finding.summary}{#if finding.remedy}<br /><small>{finding.remedy}</small>{/if}</span>
          </li>
        {/each}
      </ul>
      <aside class="cta">
        <strong>{report.cta.headline}</strong>
        <a class="button primary" href={report.cta.href}>{report.cta.label}</a>
      </aside>
      <h3>Limits of this check</h3>
      <ul class="limits">
        {#each report.limits as limit (limit)}<li>{limit}</li>{/each}
      </ul>
    </section>
  {/if}
</div>

<style>
  .detector { display: grid; grid-template-columns: minmax(0, 1fr); gap: 1.25rem; max-width: 52rem; overflow-wrap: anywhere; }
  .detector-form { display: grid; gap: 0.5rem; }
  .row { display: flex; gap: 0.5rem; flex-wrap: wrap; }
  .row input { flex: 1 1 16rem; }
  textarea, input { font: inherit; padding: 0.6rem; border: 1px solid var(--line, #ccd); border-radius: 8px; }
  textarea { font-family: ui-monospace, monospace; font-size: 0.85rem; }
  .hint { color: var(--muted, #667); font-weight: normal; font-size: 0.9em; }
  .detector-error { color: #9b1c1c; background: #fdecec; padding: 0.6rem 0.8rem; border-radius: 8px; }
  .detector-report { border: 1px solid var(--line, #dde); border-radius: 12px; padding: 1.25rem; display: grid; gap: 0.75rem; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 0.5rem; }
  .vendors li { display: flex; gap: 0.5rem; flex-wrap: wrap; align-items: center; }
  .tag { font-size: 0.8rem; padding: 0.1rem 0.5rem; border-radius: 999px; background: var(--surface-2, #eef); }
  code { font-size: 0.8rem; color: var(--muted, #667); }
  .findings li { display: flex; gap: 0.6rem; }
  .severity { text-transform: uppercase; font-size: 0.7rem; font-weight: 700; min-width: 3.5rem; padding-top: 0.15rem; }
  .fail .severity { color: #b42318; }
  .warn .severity { color: #b54708; }
  .pass .severity { color: #067647; }
  .info .severity { color: #175cd3; }
  .cta { display: flex; justify-content: space-between; align-items: center; gap: 1rem; flex-wrap: wrap; padding: 1rem; border-radius: 10px; background: var(--surface-2, #f3f4ff); }
  .limits li { font-size: 0.9rem; color: var(--muted, #556); }
</style>
