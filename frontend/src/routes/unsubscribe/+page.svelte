<script lang="ts">
  // Unsubscribe link from a briefing email. Nothing changes until the reader confirms, so link
  // scanners that open the page do not unsubscribe anyone. Mail clients that support one-click
  // unsubscribe POST to the API directly (List-Unsubscribe-Post).
  import { page } from '$app/state';
  import { PUBLIC_API_BASE_URL } from '$app/env/public';
  import { ApiClient } from '#lib/api.ts';
  import { CADENCE_LABEL } from '#lib/briefings.ts';

  const api = new ApiClient(PUBLIC_API_BASE_URL || '/api', fetch, false);
  const token = $derived(page.url.searchParams.get('token') ?? '');
  let phase = $state<'ready' | 'busy' | 'done' | 'error'>('ready');
  let message = $state('');

  async function confirm() {
    phase = 'busy';
    try {
      const result = await api.unsubscribeBriefing(token);
      message = `You will no longer receive the ${CADENCE_LABEL[result.cadence].toLowerCase()}.`;
      phase = 'done';
    } catch {
      message = 'This unsubscribe link is not valid. You can turn email reports off in your account settings.';
      phase = 'error';
    }
  }
</script>

<svelte:head>
  <title>Unsubscribe · Slimlytics</title>
  <meta name="robots" content="noindex" />
</svelte:head>

<main class="unsubscribe">
  <h1>Unsubscribe</h1>
  {#if phase === 'done' || phase === 'error'}
    <p role="status">{message}</p>
    <p><a href="/account">Email settings</a></p>
  {:else if token}
    <p>Stop receiving this Slimlytics email report?</p>
    <button class="primary" disabled={phase === 'busy'} onclick={() => void confirm()}>Unsubscribe</button>
  {:else}
    <p>This link is missing its token. You can turn email reports off in your <a href="/account">account settings</a>.</p>
  {/if}
</main>

<style>
  .unsubscribe {
    max-width: 32rem;
    margin: 4rem auto;
    padding: 0 1rem;
  }
</style>
