<script lang="ts">
  import '../app.css';
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { beforeNavigate } from '$app/navigation';
  import { canonicalUrl } from '#lib/canonical.ts';
  import { applyTheme, type Theme } from '#lib/ui.ts';

  let { children } = $props();
  const canonical = $derived(canonicalUrl(page.url.origin, page.url.pathname));
  const shared = $derived(isShared(page.route.id));
  function isShared(id: string | null) {
    return id === '/share/[token]' || id === '/embed/[token]';
  }
  // Cross this boundary in a fresh document, before SPA history observers see the token.
  beforeNavigate(({ to, willUnload, cancel }) => {
    if (!willUnload && to && isShared(to.route.id) && !shared) {
      cancel();
      window.location.assign(to.url.href);
    }
  });
  onMount(() => {
    if (shared) return;
    const theme = (localStorage.getItem('slimlytics_theme') ?? 'system') as Theme;
    applyTheme(theme);
  });
</script>
<svelte:head>
  {#if canonical}
    <link rel="canonical" href={canonical} />
  {/if}
  <!-- Shared links may be white-label (#161): SharedPage sets a title once the link is known, and
       a link preview never shows product marketing to a client. -->
  {#if !shared}
    <title>Slimlytics · Private web analytics</title>
    <!-- Social previews need absolute URLs; the origin comes from ORIGIN when server-rendered. -->
    <meta property="og:site_name" content="Slimlytics" />
    <meta property="og:type" content="website" />
    <meta property="og:url" content={page.url.origin + page.url.pathname} />
    <meta property="og:title" content="Slimlytics · Privacy-first web analytics" />
    <meta
      property="og:description"
      content="Stop checking your analytics. Start acting on them. Private, open-source web analytics that ranks what changed across your sites, for you and your coding agent."
    />
    <meta property="og:image" content={`${page.url.origin}/og-image.jpg`} />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta
      property="og:image:alt"
      content="Slimlytics: Know what works. Skip the noise. Privacy-first, open-source web analytics."
    />
    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:image" content={`${page.url.origin}/og-image.jpg`} />
  {/if}
</svelte:head>
<a class="skip-link" href="#main">Skip to content</a>
{@render children()}
