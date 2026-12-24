<script lang="ts">
  import { PUBLIC_DEMO_MODE } from '$app/env/public';
  import ActionDemo from '#lib/components/marketing/ActionDemo.svelte';

  const demo = PUBLIC_DEMO_MODE === 'true';
</script>

<svelte:head>
  <title>Demo: decide what to fix across your sites · Slimlytics</title>
  <meta
    name="description"
    content="Try the Slimlytics Needs attention panel with sample data. See what changed across three sites, why it matters and how to hand it to your coding agent. No account needed."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Demo · sample data</p>
    <h1>Pick the problem worth fixing</h1>
    <p class="mkt-lead">
      This is the panel that opens your dashboard, filled with made-up numbers for three sites.
      Change the period or the order, then choose a finding to hand to your agent.
    </p>
  </header>

  <section class="mkt-section demo-section" aria-labelledby="demo-title">
    <h2 id="demo-title" class="sr-only">Try it</h2>
    <noscript><p>The demo needs JavaScript. <a href="/docs">Read the docs</a> to see how it works.</p></noscript>
    <ActionDemo />
    <p class="demo-privacy">
      The panel shows aggregate counts only: no visitor IDs, no form values.
      <a href="/privacy">Read the privacy model</a>
    </p>
  </section>

  <section class="mkt-section" aria-labelledby="demo-next">
    <div class="mkt-section-head">
      <h2 id="demo-next">See it with your own sites</h2>
      <p>
        Add a site and install one script tag. The 7-day view compares the last 7 complete days
        with the previous 7. Findings depend on traffic and available history.
      </p>
    </div>
    <div class="mkt-hero-actions">
      <a class="primary" href="/register" data-slimlytics-cta="demo_start">Start free in the cloud</a>
      <a class="secondary" href="/docs/mcp" data-slimlytics-cta="demo_connect_agent">Connect your agent</a>
      {#if demo}
        <a class="secondary" href="/login">Open the full demo dashboard</a>
      {/if}
    </div>
  </section>
</main>

<style>
  .demo-section { padding-top: 0; }
  .demo-privacy { margin: 20px 0 0; color: var(--m-muted); }
  .demo-privacy a { color: var(--m-accent); }
</style>
