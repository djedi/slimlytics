<script lang="ts">
  import {
    DUAL_RUN_CHECKS,
    MAX_EXPORT_BYTES,
    METRIC_DIFFERENCES,
    UTM_PARAMETERS,
    mapEvents,
    mapUtmParameter,
    validateExport,
    type ExportReport,
    type MappingStatus
  } from '#lib/ga4-migration.ts';

  let eventText = $state('page_view\nfile_download\nform_submit\nsign_up\npurchase');
  let csvText = $state('');
  let fileError = $state('');
  let checks = $state(DUAL_RUN_CHECKS.map(() => false));

  const mapped = $derived(mapEvents(eventText));
  const autoKeys = $derived([...new Set(mapped.mappings.flatMap(m => (m.autoEvent ? [m.autoEvent] : [])))]);
  const goals = $derived(mapped.mappings.flatMap(m => (m.goal ? [m.goal] : [])));
  const customCode = $derived(mapped.mappings.flatMap(m => (m.status === 'custom' && m.code ? [m.code] : [])));
  const snippet = $derived(
    `<script async src="https://slimlytics.com/tracker.js"\n  data-write-key="YOUR_WRITE_KEY"\n  data-endpoint="https://slimlytics.com/api/collect"` +
      (autoKeys.length ? `\n  data-auto-events="${autoKeys.join(',')}"` : '') +
      `></` + `script>`

  );
  const report: ExportReport | undefined = $derived(csvText.trim() ? validateExport(csvText) : undefined);
  const done = $derived(checks.filter(Boolean).length);
  const utm = UTM_PARAMETERS.map(mapUtmParameter);

  const label: Record<MappingStatus, string> = {
    automatic: 'Automatic',
    'opt-in': 'Opt-in automatic',
    custom: 'Custom event',
    derived: 'Computed for you',
    unsupported: 'Not supported'
  };

  async function loadFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    fileError = '';
    if (!file) return;
    csvText = '';
    if (file.size > MAX_EXPORT_BYTES) {
      fileError = `That file is ${(file.size / 1024 / 1024).toFixed(1)} MB; split it into files under ${MAX_EXPORT_BYTES / 1024 / 1024} MB.`;
      input.value = '';
      return;
    }
    try {
      const text = new TextDecoder('utf-8', { fatal: true }).decode(await file.arrayBuffer());
      if (input.files?.[0] !== file || csvText) return;
      if (!text.trim()) fileError = 'The export is empty.';
      else csvText = text;
    } catch {
      if (input.files?.[0] === file) fileError = 'Cannot read file. Choose a UTF-8 CSV.';
    }
  }
</script>

<div class="ga4">
  <section aria-labelledby="ga4-events">
    <h2 id="ga4-events">1. Map your events</h2>
    <label for="ga4-event-names">GA4 event names</label>
    <textarea id="ga4-event-names" rows="5" spellcheck="false" bind:value={eventText} aria-describedby="ga4-event-hint"></textarea>
    <small id="ga4-event-hint" class="hint">One per line or comma separated. Find them in GA4 under Admin → Events.</small>
    {#if mapped.invalid.length}
      <ul class="warnings" aria-label="Rejected event names">
        {#each mapped.invalid as item, i (i)}<li>{item.name}: {item.reason}</li>{/each}
      </ul>
    {/if}
    {#if mapped.truncated}<p class="warnings">Only the first 200 event names are shown.</p>{/if}
    {#if mapped.mappings.length}
      <div class="scroll" tabindex="-1">
        <table aria-label="Event mapping">
          <thead><tr><th scope="col">GA4 event</th><th scope="col">Slimlytics</th><th scope="col">How</th></tr></thead>
          <tbody>
            {#each mapped.mappings as m (m.ga4)}
              <tr>
                <th scope="row"><code>{m.ga4}</code></th>
                <td><span class="badge {m.status}">{label[m.status]}</span>{#if m.slimlytics}<code>{m.slimlytics}</code>{/if}</td>
                <td>{m.note}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>

  <section aria-labelledby="ga4-install">
    <h2 id="ga4-install">2. Install</h2>
    <p>Add this next to your GA4 tag. Replace <code>YOUR_WRITE_KEY</code> with the key from your site settings, or use the first-party proxy snippet from the dashboard.</p>
    <pre aria-label="Install snippet"><code>{snippet}</code></pre>
    {#if customCode.length}
      <p>After the tracker loads, call each example only in its matching action handler. Replace sample amounts and currencies. Never run these on page load.</p>
      <pre aria-label="Event examples"><code>{customCode.join('\n')}</code></pre>
    {/if}
  </section>

  <section aria-labelledby="ga4-goals">
    <h2 id="ga4-goals">3. Recreate key events as goals</h2>
    {#if goals.length}
      <ul aria-label="Goal suggestions">
        {#each goals as goal (goal.name)}<li>Goal <strong>{goal.name}</strong> matches event <code>{goal.eventName}</code></li>{/each}
      </ul>
      <p class="hint">Create them under Site → Goals. A video goal matches all video actions; use distinct custom events to separate them. Add a path pattern such as <code>/checkout%</code> to limit a goal to part of the site.</p>
    {:else}
      <p>Add custom or opt-in events above to get goal suggestions.</p>
    {/if}
  </section>

  <section aria-labelledby="ga4-utm">
    <h2 id="ga4-utm">4. Campaign tags</h2>
    <p>Keep your existing links. Slimlytics collects all five standard tags. Campaigns groups by campaign name.</p>
    <table aria-label="UTM mapping">
      <tbody>
        {#each utm as u (u.parameter)}
          <tr><th scope="row"><code>{u.parameter}</code></th><td>{u.supported ? 'Supported' : 'Not reported'}</td><td>{u.note}</td></tr>
        {/each}
      </tbody>
    </table>
  </section>

  <section aria-labelledby="ga4-export">
    <h2 id="ga4-export">5. Check a GA4 export</h2>
    <p>Files are read in this browser tab and never uploaded. Use anonymized samples. Results include headers, event names and counts. No history is imported.</p>
    <label for="ga4-file">Choose a GA4 CSV file</label>
    <input id="ga4-file" type="file" accept=".csv,text/csv" onchange={loadFile} />
    {#if fileError}<p role="alert" class="error">{fileError}</p>{/if}
    <label for="ga4-csv">Or paste a GA4 CSV export</label>
    <textarea id="ga4-csv" rows="6" spellcheck="false" oninput={() => { fileError = ''; }} bind:value={csvText}></textarea>
    {#if report}
      <div role="region" aria-label="Export check" class="report">
        {#if report.errors.length}
          <p role="alert" class="error">{report.errors.join(' ')}</p>
        {:else}
          <p>
            {report.rowCount} row{report.rowCount === 1 ? '' : 's'} read{#if report.rejected.length}, {report.rejected.length} rejected{/if}.
            {#if report.redactedValues}URLs with potentially private query parameters: {report.redactedValues}. Remove sensitive data before sharing.{/if}
          </p>
        {/if}
        {#if report.columns.length}
          <table aria-label="Columns">
            <thead><tr><th scope="col">Column</th><th scope="col">Status</th><th scope="col">Values</th><th scope="col">Notes</th></tr></thead>
            <tbody>
              {#each report.columns as c, i (i)}
                <tr class={c.status}><th scope="row">{c.name}</th><td>{c.status === 'mapped' ? `Mapped → ${c.target}` : c.status === 'identifier' ? 'Identifier, ignored' : 'Unsupported'}</td><td>{c.nonEmpty}</td><td>{c.note}</td></tr>
              {/each}
            </tbody>
          </table>
          {#if report.rejected.length}
            <h3>Rows not read</h3>
            <ul class="warnings">
              {#each report.rejected.slice(0, 50) as r (r.line)}<li>Line {r.line}: {r.message}</li>{/each}
              {#if report.rejected.length > 50}<li>…and {report.rejected.length - 50} more.</li>{/if}
            </ul>
          {/if}
          {#if report.invalidEventNames}<p class="warnings">{report.invalidEventNames} event names exceed 120 characters or fail the letter-first letters/digits/underscore rule and cannot be tracked as-is.</p>{/if}
          {#if report.comments}<p>Skipped {report.comments} # comment lines.</p>{/if}
          {#if report.omittedEvents}<p>Showing top 200 events; {report.omittedEvents} more not shown.</p>{/if}
          {#if report.events.length}
            <h3>Events (row counts when Event count is absent)</h3>
            <ul>
              {#each report.events as e (e.name)}<li><code>{e.name}</code> — {e.count.toLocaleString('en-US')}: {label[e.mapping.status]}</li>{/each}
            </ul>
          {/if}
        {/if}
      </div>
    {/if}
  </section>

  <section aria-labelledby="ga4-dual">
    <h2 id="ga4-dual">6. Run both and verify</h2>
    <p role="status">{done} of {checks.length} checks done</p>
    <ul class="checks">
      {#each DUAL_RUN_CHECKS as check, i (check)}
        <li><label><input type="checkbox" bind:checked={checks[i]} /> {check}</label></li>
      {/each}
    </ul>
  </section>

  <section aria-labelledby="ga4-diff">
    <h2 id="ga4-diff">7. Expect these differences</h2>
    <table aria-label="Metric differences">
      <thead><tr><th scope="col">GA4</th><th scope="col">Slimlytics</th><th scope="col">What to expect</th></tr></thead>
      <tbody>
        {#each METRIC_DIFFERENCES as d (d.metric)}<tr><th scope="row">{d.metric}</th><td>{d.slimlytics}</td><td>{d.expected}</td></tr>{/each}
      </tbody>
    </table>
  </section>
</div>

<style>
  .ga4 { display: grid; gap: 2rem; max-width: 60rem; overflow-wrap: anywhere; }
  section, .report { min-width: 0; display: grid; gap: 0.6rem; }
  textarea, input[type='file'] { font: inherit; width: 100%; box-sizing: border-box; padding: 0.6rem; border: 1px solid var(--line, #ccd); border-radius: 8px; }
  textarea { font-family: ui-monospace, monospace; font-size: 0.9rem; }
  label { font-weight: 600; }
  .checks label { font-weight: normal; }
  .hint { color: var(--muted, #556); font-size: 0.9em; }
  .error { color: #9b1c1c; }
  .warnings { color: #7a3e00; }
  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; width: 100%; font-size: 0.95rem; }
  table td:last-child { width: auto; }
  th, td { text-align: left; vertical-align: top; padding: 0.45rem; border-bottom: 1px solid var(--line, #dde); }
  pre { background: var(--surface-2, #f3f4ff); padding: 1rem; border-radius: 10px; overflow-x: auto; white-space: pre-wrap; }
  code { font-family: ui-monospace, monospace; }
  .badge { display: inline-block; margin-right: 0.4rem; padding: 0.1rem 0.45rem; border-radius: 999px; font-size: 0.8rem; background: #eef; }
  .badge.unsupported { background: #fde8e8; }
  .badge.derived { background: #eee; }
  tr.unsupported td:nth-child(2) { color: #7a3e00; }
  tr.identifier td:nth-child(2) { color: #9b1c1c; }
  .checks { list-style: none; padding: 0; display: grid; gap: 0.4rem; }
  pre, input, textarea { min-width: 0; }
</style>
