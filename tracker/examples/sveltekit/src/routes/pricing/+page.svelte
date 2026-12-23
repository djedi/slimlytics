<script lang="ts">
  import { track } from '$lib/slimlytics';
</script>

<svelte:head><title>Pricing | Slimlytics example</title></svelte:head>
<h1>Pricing</h1>
<button onclick={() => track('signup_click', { plan: 'pro' })}>Start trial</button>
