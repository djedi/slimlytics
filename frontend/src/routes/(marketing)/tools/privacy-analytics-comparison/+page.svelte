<script lang="ts">
  import { STALE_AFTER_DAYS, comparison, comparisonAgeDays, verdictLabels } from '#lib/privacy-comparison.ts';

  const checked = new Date(`${comparison.checkedOn}T00:00:00Z`).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    timeZone: 'UTC'
  });
  const stale = comparisonAgeDays() > STALE_AFTER_DAYS;
</script>

<svelte:head>
  <title>Privacy-friendly analytics compared · Slimlytics</title>
  <meta
    name="description"
    content="Compare Slimlytics, Plausible CE and Matomo On-Premise on cookies, open-source licensing and self-hosting, with dates and sources."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Free resource</p>
    <h1>Privacy-friendly analytics compared</h1>
    <p class="mkt-lead">
      Compare three self-hostable tools. Cookieless tracking alone does not determine your consent
      obligations. Every answer links to its source. We make Slimlytics, so check
      the sources rather than taking our word for it.
    </p>
    <p>Last checked <time datetime={comparison.checkedOn}>{checked}</time>.</p>
    {#if stale}
      <p role="note" class="stale">
        This comparison is over {STALE_AFTER_DAYS} days old and products may have changed. Follow the sources.
      </p>
    {/if}
  </header>

  <section class="mkt-section" aria-labelledby="criteria">
    <h2 id="criteria">Criteria</h2>
    <dl class="criteria">
      {#each comparison.criteria as criterion (criterion.id)}
        <dt>{criterion.label}</dt>
        <dd>{criterion.definition}</dd>
      {/each}
    </dl>
  </section>

  <section class="mkt-section" aria-labelledby="table-title">
    <h2 id="table-title">Comparison</h2>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="scroll" role="region" aria-labelledby="table-title" tabindex="0">
      <table>
        <caption>Checked {checked}. Each answer links its source.</caption>
        <thead>
          <tr>
            <th scope="col">Product</th>
            {#each comparison.criteria as criterion (criterion.id)}<th scope="col">{criterion.label}</th>{/each}
          </tr>
        </thead>
        <tbody>
          {#each comparison.products as product (product.name)}
            <tr>
              <th scope="row">{product.name}</th>
              {#each comparison.criteria as criterion (criterion.id)}
                {@const cell = product.values[criterion.id]}
                <td data-label={criterion.label}>
                  <strong class="verdict {cell.verdict}">{verdictLabels[cell.verdict]}</strong>
                  {cell.note}
                  <a href={cell.source} rel="noopener noreferrer external">Source<span class="sr-only"> for {product.name}, {criterion.label}</span></a>
                </td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="hint">
      Spotted something out of date? <a href="https://github.com/djedi/slimlytics/issues">Open an issue</a> with a source and we will fix it.
    </p>
  </section>

  <section class="mkt-section" aria-labelledby="next">
    <h2 id="next">Try it</h2>
    <p class="tool-links">
      <a class="button primary" href="/register">Start tracking free</a>
      <a class="button" href="/tools/utm-builder">Build a campaign URL</a>
      <a href="/privacy">How Slimlytics handles data</a>
    </p>
  </section>
</main>

<style>
  main { overflow-wrap: anywhere; }
  .criteria dt { font-weight: 700; margin-top: 0.75rem; }
  .criteria dd { margin: 0.2rem 0 0; }
  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; width: 100%; min-width: 40rem; }
  caption { text-align: left; padding-bottom: 0.5rem; color: var(--muted, #556); }
  th, td { text-align: left; vertical-align: top; padding: 0.6rem; border-bottom: 1px solid var(--line, #dde); }
  .verdict { display: block; }
  .yes { color: #067647; }
  .no { color: #b42318; }
  .partial { color: #b54708; }
  .stale { background: #fff4e5; padding: 0.6rem 0.8rem; border-radius: 8px; }
  .hint { color: var(--muted, #556); }
  .tool-links { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
  @media (max-width: 40rem) {
    table { min-width: 0; }
    thead { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
    tr, td, tbody th { display: block; }
    tr { border-bottom: 2px solid var(--line, #dde); padding: 0.5rem 0; }
    td { border: 0; padding: 0.3rem 0.6rem; }
    td::before { content: attr(data-label); display: block; font-size: 0.8rem; color: var(--muted, #556); }
  }
</style>
