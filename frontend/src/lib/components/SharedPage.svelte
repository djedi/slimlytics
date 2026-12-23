<script lang="ts">
  // Loads a shared dashboard by token, asks for the password when the link has one, and keeps
  // the unlock for this tab only (sessionStorage), so closing the tab forgets it.
  import { onMount } from 'svelte';
  import SharedDashboard from '#lib/components/SharedDashboard.svelte';
  import { safeLogo } from '#lib/branding.ts';
  import { accessKey, fetchShared, sharedTitle, unlockShared, type SharedView } from '#lib/shares.ts';

  let { token, base, embed = false }: { token: string; base: string; embed?: boolean } = $props();

  let view = $state<SharedView | null>(null);
  let error = $state('');
  let password = $state('');
  let unlockError = $state('');
  let busy = $state(false);

  function storedAccess() {
    try {
      return sessionStorage.getItem(accessKey(token));
    } catch {
      return null;
    }
  }

  async function load() {
    error = '';
    try {
      view = await fetchShared(base, token, storedAccess());
    } catch (cause) {
      view = null;
      error = cause instanceof Error ? cause.message : 'This shared dashboard could not be loaded.';
    }
  }

  async function unlock(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    unlockError = '';
    try {
      const { accessToken } = await unlockShared(base, token, password);
      try {
        sessionStorage.setItem(accessKey(token), accessToken);
      } catch {
        /* storage disabled: unlock lasts for this page view only */
      }
      password = '';
      view = await fetchShared(base, token, accessToken);
    } catch (cause) {
      unlockError = cause instanceof Error ? cause.message : 'Could not unlock this dashboard.';
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void load();
  });

  // Without attribution the browser tab must not show the product's icon either.
  $effect(() => {
    if (!view || view.attribution) return;
    const icon = (!view.locked && safeLogo(view.brand?.logo)) || 'data:,';
    const restore = [...document.head.querySelectorAll('link[rel="icon"], link[rel="apple-touch-icon"]')].map((link) => {
      const previous = link.getAttribute('href') ?? '';
      link.setAttribute('href', icon);
      return () => link.setAttribute('href', previous);
    });
    return () => restore.forEach((undo) => undo());
  });
</script>

<svelte:head><title>{sharedTitle(view)}</title></svelte:head>

{#if error}
  <main class="shared-message" id="main"><p role="alert">{error}</p></main>
{:else if !view}
  <main class="shared-message" id="main"><p class="muted">Loading…</p></main>
{:else if view.locked}
  <main class="shared-message" id="main">
    <form onsubmit={unlock}>
      <h1>Password required</h1>
      <p class="muted">This read-only dashboard is protected. Enter the password you were given.</p>
      <label>
        <span>Password</span>
        <input type="password" bind:value={password} autocomplete="current-password" required disabled={busy} />
      </label>
      {#if unlockError}<p class="alert" role="alert">{unlockError}</p>{/if}
      <button class="primary" type="submit" disabled={busy || !password}>{busy ? 'Checking…' : 'View dashboard'}</button>
    </form>
  </main>
{:else}
  <main id="main"><SharedDashboard {view} {embed} /></main>
{/if}

<style>
  .shared-message {
    max-width: 28rem;
    margin: 4rem auto;
    padding: 0 1rem;
  }
  form,
  label {
    display: grid;
    gap: 10px;
  }
</style>
