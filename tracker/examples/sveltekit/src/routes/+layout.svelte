<script lang="ts">
  import { afterNavigate } from '$app/navigation';
  import { recordNavigation } from '@slimlytics/tracker/sveltekit';
  import { analytics, logDiagnostics } from '$lib/slimlytics';
  import ConsentBanner from '$lib/ConsentBanner.svelte';

  let { children } = $props();

  // Runs after hydration (first screen) and after every client-side navigation; never on the server.
  afterNavigate((navigation) => recordNavigation(analytics(), navigation));
  afterNavigate(logDiagnostics);
</script>

<nav><a href="/">Home</a> · <a href="/pricing">Pricing</a></nav>
<main>{@render children()}</main>
<ConsentBanner />
