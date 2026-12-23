<script lang="ts">
  import { env } from '$env/dynamic/public';
  import { setConsent } from '$lib/slimlytics';

  // Minimal example: asks on every load. Persist the visitor's choice in a real app.
  let open = $state(env.PUBLIC_SLIMLYTICS_REQUIRE_CONSENT === 'true');
  const choose = (granted: boolean) => {
    setConsent(granted);
    open = false;
  };
</script>

{#if open}
  <aside aria-label="Analytics consent">
    <p>Allow cookieless, privacy-friendly analytics?</p>
    <button onclick={() => choose(true)}>Allow</button>
    <button onclick={() => choose(false)}>Decline</button>
  </aside>
{/if}
