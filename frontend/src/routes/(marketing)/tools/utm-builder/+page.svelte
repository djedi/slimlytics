<script lang="ts">
  import UtmBuilder from '#lib/components/marketing/UtmBuilder.svelte';

</script>

<svelte:head>
  <title>Free UTM builder for campaign links · Slimlytics</title>
  <meta
    name="description"
    content="Build and copy encoded UTM campaign links in your browser. Validate the address and strip common sensitive query parameters."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Free tool</p>
    <h1>UTM campaign URL builder</h1>
    <p class="mkt-lead">
      Tag the links you share so your analytics can tell which newsletter, post or partner sent
      each visitor. Values are encoded for you, existing query parameters are kept, and private
      parameters such as tokens or email addresses are removed before you copy.
    </p>
  </header>

  <section class="mkt-section" aria-label="Builder">
    <UtmBuilder />
  </section>

  <section class="mkt-section" aria-labelledby="utm-next">
    <h2 id="utm-next">See which campaigns work</h2>
    <p>
      Install the cookieless tracker on your destination site, then check the Campaigns report
      to see which tagged links bring visitors.
    </p>
    <p class="tool-links">
      <a class="button primary" href="/register">Start tracking free</a>
      <a class="button" href="/docs#tracking-setup">Install the tracker</a>
      <a href="/tools/privacy-analytics-comparison">Compare privacy-friendly analytics</a>
    </p>
  </section>
</main>

<style>
  main { overflow-wrap: anywhere; }
  .tool-links { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }
</style>
