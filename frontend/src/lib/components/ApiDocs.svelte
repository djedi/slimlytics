<script lang="ts">
  import '@scalar/api-reference/style.css';
  import { onMount } from 'svelte';

  let loadError = $state(false);

  onMount(() => {
    let mounted = true;
    void import('@scalar/api-reference')
      .then(({ createApiReference }) => {
        if (!mounted) return;
        createApiReference('#scalar-api-reference', {
          url: '/api/openapi.json',
          theme: 'purple',
          layout: 'modern',
          hideModels: false,
          hideDownloadButton: false,
          showSidebar: true,
          telemetry: false,
          withDefaultFonts: false
        });
      })
      .catch(() => {
        if (mounted) loadError = true;
      });
    return () => {
      mounted = false;
    };
  });
</script>

<svelte:head>
  <title>API Reference — Slimlytics</title>
  <meta name="description" content="Interactive OpenAPI reference for the Slimlytics API" />
</svelte:head>

<main class="api-introduction">
  <div>
    <p class="eyebrow">Slimlytics API</p>
    <h1>Build with the Slimlytics API</h1>
    <p>Explore the API reference, then create an account to set up your first site.</p>
  </div>
  <nav aria-label="API documentation next steps">
    <a class="primary-action" href="/register">Create an account</a>
    <a href="/docs">Read setup documentation</a>
  </nav>
</main>

<noscript>
  JavaScript is required for the interactive Scalar reference. Download the
  <a href="/api/openapi.json">OpenAPI 3.1 document</a> instead.
</noscript>

{#if loadError}
  <main class="fallback">
    <h1>API reference failed to load</h1>
    <p>The machine-readable API contract is still available.</p>
    <a href="/api/openapi.json">Download OpenAPI 3.1 JSON</a>
  </main>
{/if}

<div id="scalar-api-reference" aria-label="Slimlytics API reference"></div>

<style>
  :global(body) { margin: 0; }
  .api-introduction {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 2rem;
    max-width: 80rem;
    margin: 0 auto;
    padding: 1.5rem 2rem;
    font-family: system-ui, sans-serif;
  }
  .eyebrow { margin: 0 0 .35rem; color: #087f5b; font-size: .875rem; font-weight: 700; letter-spacing: .04em; text-transform: uppercase; }
  h1 { margin: 0; font-size: clamp(1.5rem, 3vw, 2rem); }
  .api-introduction p:not(.eyebrow) { margin: .5rem 0 0; color: #495057; }
  nav { display: flex; flex-wrap: wrap; gap: .75rem; align-items: center; }
  nav a { color: #087f5b; font-weight: 600; text-underline-offset: .2em; }
  nav .primary-action { background: #087f5b; border-radius: .375rem; color: white; padding: .7rem 1rem; text-decoration: none; }
  .fallback { max-width: 48rem; margin: 4rem auto; padding: 2rem; font-family: system-ui, sans-serif; }
  .fallback a { color: #12b886; }
  @media (max-width: 42rem) {
    .api-introduction { align-items: flex-start; flex-direction: column; gap: 1rem; padding: 1.25rem; }
  }
</style>
