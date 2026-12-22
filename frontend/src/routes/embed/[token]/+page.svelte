<script lang="ts">
  // Embeddable chart for an iframe on another website (#147). See docs/SHARING.md.
  import { page } from '$app/state';
  import { PUBLIC_API_BASE_URL } from '$app/env/public';
  import SharedPage from '#lib/components/SharedPage.svelte';
</script>

<svelte:head>
  <title>Embedded chart · Slimlytics</title>
  <meta name="referrer" content="no-referrer" />
  <meta name="robots" content="noindex" />
</svelte:head>

{#key page.params.token}
  <SharedPage token={page.params.token ?? ''} base={PUBLIC_API_BASE_URL || '/api'} embed />
{/key}
