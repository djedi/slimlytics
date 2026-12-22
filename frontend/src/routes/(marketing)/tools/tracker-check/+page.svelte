<script lang="ts">
  import { PUBLIC_API_BASE_URL } from '$app/env/public';
  import TrackerDetector from '#lib/components/marketing/TrackerDetector.svelte';
</script>

<svelte:head>
  <title>Free tracker detector and tracking health checker · Slimlytics</title>
  <meta
    name="description"
    content="See which analytics, tag manager, session replay and ad trackers a page loads, spot duplicate or retired tags, and learn what needs consent. Paste HTML to check it privately in your browser."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Free tool</p>
    <h1>Tracker detector and tracking health checker</h1>
    <p class="mkt-lead">
      Find out which analytics and tracking tools a page loads, whether any are duplicated or
      retired, and which typically need cookie consent. Pasting the page source keeps the check
      entirely in your browser; checking by address fetches one public page and stores nothing.
    </p>
  </header>

  <section class="mkt-section">
    <TrackerDetector base={PUBLIC_API_BASE_URL || '/api'} />
  </section>
</main>
