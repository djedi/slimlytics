<script lang="ts">
  // Public stats pages and client links (#147). See docs/SHARING.md.
  import { page } from '$app/state';
  import { PUBLIC_API_BASE_URL } from '$app/env/public';
  import SharedPage from '#lib/components/SharedPage.svelte';
</script>

<svelte:head>
  <title>Shared dashboard · Slimlytics</title>
  <!-- The token is in the URL: never leak it through Referer, and never index client links. -->
  <meta name="referrer" content="no-referrer" />
  <meta name="robots" content="noindex" />
</svelte:head>

{#key page.params.token}
  <SharedPage token={page.params.token ?? ''} base={PUBLIC_API_BASE_URL || '/api'} />
{/key}
