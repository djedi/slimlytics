<script lang="ts">
  import { checkAiCrawlers, normalizePath, type Status } from '#lib/ai-crawler-policy.ts';

  let { initial = '' }: { initial?: string } = $props();

  // svelte-ignore state_referenced_locally
  let robots = $state(initial);
  let pathInput = $state('');
  const path = $derived(normalizePath(pathInput));
  const check = $derived(robots.trim() && path.path ? checkAiCrawlers(robots, path.path) : null);
  const label: Record<Status, string> = { allowed: 'Allowed', blocked: 'Blocked', uncertain: 'Uncertain' };
  const purpose = { training: 'Model training', search: 'AI search', user: 'User-requested fetch' };

  function reset() {
    robots = '';
    pathInput = '';
  }
</script>

<form class="checker" onsubmit={(event) => event.preventDefault()} novalidate>
  <div class="field">
    <label for="robots-text">robots.txt rules</label>
    <textarea
      id="robots-text"
      rows="10"
      spellcheck="false"
      autocomplete="off"
      aria-describedby="robots-hint"
      bind:value={robots}
    ></textarea>
    <small id="robots-hint" class="hint">Paste the contents of your /robots.txt. Nothing is uploaded.</small>
  </div>
  <div class="field">
    <label for="robots-path">Path to check</label>
    <input
      id="robots-path"
      type="text"
      autocomplete="off"
      spellcheck="false"
      placeholder="/"
      aria-invalid={path.error ? 'true' : undefined}
      aria-describedby="robots-path-hint{path.error ? ' robots-path-error' : ''}"
      bind:value={pathInput}
    />
    <small id="robots-path-hint" class="hint">A path such as /blog/post or a full address. Defaults to the home page.</small>
    {#if path.error}<small id="robots-path-error" class="error">{path.error}</small>{/if}
  </div>
  <div class="actions"><button type="button" class="button" onclick={reset}>Reset</button></div>

  {#if check?.error}
    <p class="error" role="alert">{check.error}</p>
  {:else if check}
    {#if check.issues.length}
      <ul class="issues" aria-label="Problems in the file">
        {#each check.issues.slice(0, 20) as issue (issue.line)}<li>Line {issue.line}: {issue.message}</li>{/each}
        {#if check.issues.length > 20}<li>Showing the first 20 of {check.issues.length} problems.</li>{/if}
      </ul>
    {/if}
    <div class="scroll" role="region" aria-label="Results" tabindex="-1">
      <table>
        <thead><tr><th scope="col">Agent</th><th scope="col">Purpose</th><th scope="col">Result</th><th scope="col">Why</th></tr></thead>
        <tbody>
          {#each check.results as r (r.agent.token)}
            <tr>
              <th scope="row"><a href={r.agent.source} rel="noopener noreferrer" target="_blank">{r.agent.token}</a><br /><small>{r.agent.vendor}</small></th>
              <td>{purpose[r.agent.purpose]}</td>
              <td><span class="badge {r.status}">{label[r.status]}</span></td>
              <td>{r.reason} <small class="hint">{r.agent.note}</small></td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</form>

<style>
  .checker { display: grid; gap: 1rem; max-width: 64rem; overflow-wrap: anywhere; }
  .field { display: grid; gap: 0.3rem; }
  label { font-weight: 600; }
  textarea, input { font: inherit; padding: 0.6rem; border: 1px solid var(--line, #ccd); border-radius: 8px; width: 100%; box-sizing: border-box; }
  textarea { font-family: ui-monospace, monospace; font-size: 0.9rem; }
  input { min-height: 2.75rem; }
  input[aria-invalid='true'] { border-color: #b42318; }
  .hint { color: var(--muted, #556); font-size: 0.9em; }
  .error { color: #9b1c1c; }
  .issues { margin: 0; padding-left: 1.2rem; color: #7a3e00; }
  .actions .button { min-height: 2.75rem; }
  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; width: 100%; }
  th, td { text-align: left; vertical-align: top; padding: 0.5rem; border-bottom: 1px solid var(--line, #dde); }
  .badge { font-weight: 600; padding: 0.1rem 0.5rem; border-radius: 999px; white-space: nowrap; }
  .allowed { background: #e3f6e8; color: #145c2e; }
  .blocked { background: #fde8e8; color: #8a1c1c; }
  .uncertain { background: #fff3d6; color: #6b4300; }
</style>
