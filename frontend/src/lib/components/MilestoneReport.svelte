<script lang="ts">
  // Shareable milestone image / printable PDF builder. Entirely client-side: it never calls
  // the API or publishes anything; the owner previews, then downloads or prints.
  import type { Overview, Site } from '../api.ts';
  import {
    IMAGE_HEIGHT,
    IMAGE_WIDTH,
    MILESTONE_STATS,
    buildMilestoneReport,
    renderMilestoneSvg,
    renderPrintableHtml,
    reportFilename,
    type ReportPeriod,
    type MilestoneReport,
    type MilestoneStat
  } from '../milestone-report.ts';

  let { site, overview, period }: {
    site: Pick<Site, 'name' | 'domain'>;
    overview: Overview;
    period?: ReportPeriod;
  } = $props();

  let open = $state(false);
  let stats = $state<MilestoneStat[]>(['visitors', 'pageViews']);
  let title = $state('');
  let showSiteName = $state(true);
  let showDomain = $state(false);
  let branding = $state('');
  let attribution = $state(true);
  let link = $state('');
  let notice = $state('');

  const built = $derived.by((): { report: MilestoneReport | null; error: string } => {
    try {
      return { report: buildMilestoneReport(site, overview, { stats, title, showSiteName, showDomain, branding, attribution, link }, period), error: '' };
    } catch (err) {
      return { report: null, error: (err as Error).message };
    }
  });
  const svg = $derived(built.report ? renderMilestoneSvg(built.report) : '');
  const linkRejected = $derived(link.trim() !== '' && built.report !== null && built.report.link === null);

  function toggle(key: MilestoneStat, on: boolean) {
    stats = on ? [...stats, key] : stats.filter((k) => k !== key);
  }

  function save(blob: Blob, name: string) {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    notice = `Download requested: ${name}`;
  }

  function downloadSvg() {
    if (built.report) save(new Blob([svg], { type: 'image/svg+xml' }), reportFilename(built.report, 'svg'));
  }

  function downloadPng() {
    const report = built.report;
    if (!report) return;
    const img = new Image();
    const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' }));
    img.onload = () => {
      const canvas = document.createElement('canvas');
      canvas.width = IMAGE_WIDTH;
      canvas.height = IMAGE_HEIGHT;
      URL.revokeObjectURL(url);
      try {
        const context = canvas.getContext('2d');
        if (!context) throw new Error('Canvas unavailable');
        context.drawImage(img, 0, 0);
        canvas.toBlob((blob) => (blob ? save(blob, reportFilename(report, 'png')) : (notice = 'PNG export failed; try SVG.')), 'image/png');
      } catch {
        notice = 'PNG export failed; try SVG.';
      }
    };
    img.onerror = () => {
      URL.revokeObjectURL(url);
      notice = 'PNG export failed; try SVG.';
    };
    img.src = url;
  }

  function printPdf() {
    if (!built.report) return;
    // Isolate the print document from the dashboard and its private fields.
    const frame = document.createElement('iframe');
    frame.style.position = 'fixed';
    frame.style.width = '0';
    frame.style.height = '0';
    frame.style.border = '0';
    frame.setAttribute('aria-hidden', 'true');
    frame.srcdoc = renderPrintableHtml(built.report);
    frame.onload = () => {
      frame.contentWindow?.focus();
      frame.contentWindow?.print();
      setTimeout(() => frame.remove(), 1000);
    };
    document.body.appendChild(frame);
    notice = 'Opened the print dialog. Choose “Save as PDF” to keep a copy.';
  }
</script>

<section class="milestone-report" aria-label="Shareable milestone report">
  {#if !open}
    <button type="button" class="secondary" onclick={() => (open = true)}>Create shareable image or PDF</button>
  {:else}
    <div class="milestone-head">
      <h3>Shareable milestone report</h3>
      <button type="button" class="secondary" onclick={() => (open = false)}>Close</button>
    </div>
    <p class="muted">Nothing is published or uploaded. Review the preview, then download or print it yourself.</p>
    <div class="milestone-grid">
      <form class="milestone-options" onsubmit={(e) => e.preventDefault()}>
        <fieldset>
          <legend>Stats to include</legend>
          {#each MILESTONE_STATS as stat (stat.key)}
            <label><input type="checkbox" checked={stats.includes(stat.key)} onchange={(e) => toggle(stat.key, e.currentTarget.checked)} />{stat.label}</label>
          {/each}
        </fieldset>
        <label>Headline <input type="text" maxlength="200" bind:value={title} placeholder="Milestone report" /></label>
        <fieldset>
          <legend>Redaction</legend>
          <label><input type="checkbox" bind:checked={showSiteName} />Show site name</label>
          <label><input type="checkbox" bind:checked={showDomain} />Show domain</label>
        </fieldset>
        <label>Branding (optional) <input type="text" maxlength="200" bind:value={branding} placeholder="Your company" /></label>
        <label>Link (optional) <input type="url" bind:value={link} placeholder="https://" aria-describedby="milestone-link-hint" /></label>
        <small id="milestone-link-hint" class="muted">
          {linkRejected ? 'Link omitted: use HTTP(S), up to 80 characters.' : 'Queries and fragments are removed. Check the path for private tokens.'}
        </small>
        <label><input type="checkbox" bind:checked={attribution} />Show “Made with Slimlytics”</label>
      </form>
      <div class="milestone-preview">
        {#if built.error}
          <p role="alert">{built.error}</p>
        {:else}
          <!-- Every interpolated value is XML-escaped in renderMilestoneSvg. -->
          <div class="milestone-image">{@html svg}</div>
          <ul class="muted">
            {#each built.report?.caveats ?? [] as caveat (caveat)}<li>{caveat}</li>{/each}
          </ul>
        {/if}
        <div class="milestone-actions">
          <button type="button" disabled={!built.report} onclick={downloadSvg}>Download SVG</button>
          <button type="button" disabled={!built.report} onclick={downloadPng}>Download PNG</button>
          <button type="button" disabled={!built.report} onclick={printPdf}>Print / save as PDF</button>
        </div>
        {#if notice}<p role="status" class="muted">{notice}</p>{/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .milestone-report { margin: 1rem 0; }
  .milestone-head { display: flex; justify-content: space-between; align-items: center; gap: 1rem; }
  .milestone-grid { display: grid; grid-template-columns: minmax(14rem, 20rem) minmax(0, 1fr); gap: 1.25rem; }
  .milestone-preview, .milestone-options, fieldset { min-width: 0; overflow-wrap: anywhere; }
  @media (max-width: 760px) { .milestone-grid { grid-template-columns: 1fr; } }
  .milestone-options { display: flex; flex-direction: column; gap: 0.6rem; }
  .milestone-options fieldset { display: flex; flex-direction: column; gap: 0.3rem; border: 0; padding: 0; margin: 0; }
  .milestone-options label { display: flex; gap: 0.4rem; align-items: center; flex-wrap: wrap; }
  .milestone-image :global(svg) { width: 100%; height: auto; border-radius: 8px; }
  .milestone-actions { display: flex; gap: 0.5rem; flex-wrap: wrap; margin-top: 0.75rem; }
</style>
