<script lang="ts">
  import Ga4MigrationAssistant from '#lib/components/marketing/Ga4MigrationAssistant.svelte';
</script>

<svelte:head>
  <title>GA4 migration assistant · Slimlytics</title>
  <meta
    name="description"
    content="Map Google Analytics 4 events, key events and UTM tags to Slimlytics, check a GA4 CSV export in your browser, and plan a dual-run comparison."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Migration guide</p>
    <h1>Move from GA4 to Slimlytics</h1>
    <p class="mkt-lead">
      Map your GA4 events, key events and campaign tags, generate the install snippet, check an
      export for fields that will not carry over, and run both tools side by side before you
      switch. Everything on this page runs in your browser; exports are never uploaded.
    </p>
  </header>

  <section class="mkt-section" aria-label="Migration assistant">
    <Ga4MigrationAssistant />
  </section>

  <section class="mkt-section" aria-labelledby="ga4-next">
    <h2 id="ga4-next">Ready to start the dual run?</h2>
    <p class="tool-links">
      <a class="button primary" href="/register">Create a site</a>
      <a class="button" href="/docs#tracking-setup">Install the tracker</a>
      <a href="/tools/utm-builder">Build UTM links</a>
    </p>
  </section>
</main>

<style>
  main { overflow-wrap: anywhere; }
  .tool-links { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }
</style>
