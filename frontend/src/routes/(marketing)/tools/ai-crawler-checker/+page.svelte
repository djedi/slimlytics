<script lang="ts">
  import AiCrawlerChecker from '#lib/components/marketing/AiCrawlerChecker.svelte';
</script>

<svelte:head>
  <title>Free AI crawler robots.txt checker · Slimlytics</title>
  <meta
    name="description"
    content="Paste your robots.txt to see which AI search and training crawlers it allows or blocks. Runs in your browser."
  />
</svelte:head>

<main id="main" class="mkt-page">
  <header class="mkt-page-head">
    <p class="eyebrow">Free tool</p>
    <h1>AI crawler policy checker</h1>
    <p class="mkt-lead">
      Paste your robots.txt to see how its rules apply to the main AI search and training agents.
      The checker follows RFC 9309: the most specific User-agent group wins, the longest matching
      path rule wins, and Allow wins a tie. It runs in your browser and fetches nothing.
    </p>
  </header>

  <section class="mkt-section" aria-label="Checker">
    <AiCrawlerChecker />
  </section>

  <section class="mkt-section" aria-labelledby="ai-limits">
    <h2 id="ai-limits">What the results mean</h2>
    <ul>
      <li><strong>Allowed</strong>: your file permits this agent to fetch the path.</li>
      <li><strong>Blocked</strong>: your file asks this agent not to fetch the path.</li>
      <li>
        <strong>Uncertain</strong>: grouping is unclear, the applicable rules are malformed, or the agent fetches
        on behalf of a person and its vendor says robots.txt may not apply.
      </li>
    </ul>
    <p>
      robots.txt is a request, not access control. Allowing an agent does not guarantee it will
      crawl, cite, rank or link to your pages, and blocking one does not remove content already
      collected. Vendors change agent names; follow each agent's link for its current documentation.
      Firewalls, login walls and server errors can also block crawlers whatever the file says.
    </p>
  </section>

  <section class="mkt-section" aria-labelledby="ai-next">
    <h2 id="ai-next">See real visits</h2>
    <p>Crawler rules do not tell you who visits. Slimlytics shows which referrers send people to your site, without cookies.</p>
    <p class="tool-links">
      <a class="button primary" href="/register">Start tracking free</a>
      <a class="button" href="/tools/tracker-check">Check your tracking</a>
    </p>
  </section>
</main>

<style>
  main { overflow-wrap: anywhere; }
  .tool-links { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; }
</style>
