<script lang="ts">
  import { Bot, CircleHelp, Search } from '@lucide/svelte';
  import type { AiSourceTotals, AiVisibilityReport } from '#lib/api.ts';

  let { report }: { report: AiVisibilityReport } = $props();

  const kindLabels = { ai: 'AI assistants', search: 'Traditional search', direct: 'Direct', other: 'Other referrals' } as const;
  const plural = (value: number, noun: string) => `${value.toLocaleString()} ${noun}${value === 1 ? '' : 's'}`;
  const percent = (value: number | null) => (value === null ? '—' : `${(value * 100).toFixed(1)}%`);
  const growth = (value: number | null) =>
    value === null ? 'new' : `${value >= 0 ? '+' : ''}${Math.round(value * 100)}%`;
  // Revenue is shown in the site's currency when there is exactly one; mixed currencies are
  // summed without conversion and flagged in the limits.
  const currency = $derived(!report.hasUnknownCurrency && report.revenueCurrencies.length === 1 ? report.revenueCurrencies[0] : null);
  const money = (value: number) =>
    currency
      ? value.toLocaleString(undefined, { style: 'currency', currency, maximumFractionDigits: value >= 1000 ? 0 : 2 })
      : value.toLocaleString(undefined, { maximumFractionDigits: 2 });
  const growthNote = (row: AiSourceTotals) => (row.sessions || row.priorSessions ? growth(row.growth) : '—');

  const engines = $derived([
    ...report.search,
    ...Object.keys(report.searchCrawls)
      .filter((name) => !report.search.some((row) => row.name === name))
      .map((name) => ({ name, sessions: 0, priorSessions: 0, growth: null, pageViews: 0,
        conversions: 0, conversionRate: null, revenue: 0, taggedWithoutReferrer: 0, topPages: [] }))
  ]);

  const observed = $derived(
    report.platforms.some((p) => p.referrals.sessions > 0 || p.referrals.priorSessions > 0 || p.crawls.total > 0) ||
      report.unknowns.unattributedAiCrawls.length > 0
  );
</script>

<section class="panel insight-section ai-visibility" aria-labelledby="ai-visibility-title">
  <div class="panel-head">
    <div>
      <h2 id="ai-visibility-title">AI visibility</h2>
      <p class="panel-sub">
        People who clicked through from AI assistants, kept apart from the assistants' own crawlers, compared with
        traditional search. Sessions are credited by their first page view.
      </p>
    </div>
  </div>

  {#if report.hasUnknownCurrency}
    <p>Some revenue has an unknown currency. Totals are shown without currency symbols or conversion.</p>
  {/if}
  {#if !observed}
    <div class="empty">
      <Bot size={22} aria-hidden="true" />
      <p>No AI assistant referrals or crawls in this period.</p>
      <span>Assistant visits appear when someone clicks a link in ChatGPT, Claude, Perplexity, Gemini, Copilot or Grok.</span>
    </div>
  {:else}
    <div class="table-wrap">
      <table aria-label="AI assistants: referrals and crawls">
        <thead>
          <tr>
            <th scope="col">Assistant</th>
            <th scope="col" class="numeric">Human referrals</th>
            <th scope="col" class="numeric">Growth</th>
            <th scope="col" class="numeric">Conversions</th>
            <th scope="col" class="numeric">Revenue</th>
            <th scope="col" class="numeric" title="Indexing for the assistant's search answers">Search crawls</th>
            <th scope="col" class="numeric" title="Collecting content for model training">Training crawls</th>
            <th scope="col" class="numeric" title="Live fetches on behalf of a user's request">Agent fetches</th>
            <th scope="col">Top landing page</th>
          </tr>
        </thead>
        <tbody>
          {#each report.platforms as row (row.platform)}
            <tr>
              <th scope="row">
                {row.platform}
                {#if row.frequentCrawlsFewReferrals}
                  <span
                    class="badge warn"
                    title={`At least ${report.thresholds.minCrawls} crawls and under one visit per ${report.thresholds.crawlsPerReferral}`}
                    >Crawled often, few visits</span
                  >
                {/if}

              </th>
              <td class="numeric">
                {plural(row.referrals.sessions, 'session')}
                {#if row.referrals.taggedWithoutReferrer > 0}
                  <span class="muted small">{row.referrals.taggedWithoutReferrer} tagged without referrer</span>
                {/if}
              </td>
              <td class="numeric">{growthNote(row.referrals)}</td>
              <td class="numeric">
                {row.referrals.conversions.toLocaleString()}
                <span class="muted small">{percent(row.referrals.conversionRate)}</span>
              </td>
              <td class="numeric">{money(row.referrals.revenue)}</td>
              {#if row.crawls.attributable}
              <td class="numeric" data-crawl="search">{row.crawls.search.toLocaleString()}</td>
              <td class="numeric" data-crawl="training">{row.crawls.training.toLocaleString()}</td>
              <td class="numeric" data-crawl="agent">{row.crawls.agent.toLocaleString()}</td>
              {:else}
                <td colspan="3" class="muted">Unknown — no distinct crawler observed</td>
              {/if}
              <td>
                {#if row.topPages[0]}
                  <code>{row.topPages[0].path}</code>
                {/if}
                {#if row.crawledPages[0]}
                  <span class="muted">most crawled <code>{row.crawledPages[0].path}</code></span>
                {:else if !row.topPages[0]}<span class="muted">—</span>{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}

  <div class="two-col">
    <div>
      <h3><Search size={15} aria-hidden="true" /> AI vs. traditional search</h3>
      <div class="table-wrap">
        <table aria-label="Source comparison">
          <thead>
            <tr>
              <th scope="col">Source</th>
              <th scope="col" class="numeric">Sessions</th>
              <th scope="col" class="numeric">Growth</th>
              <th scope="col" class="numeric">Pages / session</th>
              <th scope="col" class="numeric">Conversion rate</th>
              <th scope="col" class="numeric">Revenue</th>
            </tr>
          </thead>
          <tbody>
            {#each report.sources as row (row.kind)}
              <tr>
                <th scope="row">{kindLabels[row.kind]}</th>
                <td class="numeric">{row.sessions.toLocaleString()}</td>
                <td class="numeric">{growthNote(row)}</td>
                <td class="numeric">{row.sessions ? (row.pageViews / row.sessions).toFixed(1) : '—'}</td>
                <td class="numeric">{percent(row.conversionRate)}</td>
                <td class="numeric">{money(row.revenue)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </div>
    <div>
      <h3><Search size={15} aria-hidden="true" /> Search engines</h3>
      {#if engines.length}
        <div class="table-wrap">
          <table aria-label="Traditional search engines">
            <thead>
              <tr>
                <th scope="col">Engine</th>
                <th scope="col" class="numeric">Sessions</th>
                <th scope="col" class="numeric">Growth</th>
                <th scope="col" class="numeric">Conversions</th>
                <th scope="col" class="numeric">Revenue</th>
                <th scope="col" class="numeric">Crawls</th>
                <th scope="col">Top landing page</th>
              </tr>
            </thead>
            <tbody>
              {#each engines as row (row.name)}
                <tr>
                  <th scope="row">{row.name}</th>
                  <td class="numeric">{row.sessions.toLocaleString()}</td>
                  <td class="numeric">{growthNote(row)}</td>
                  <td class="numeric">{row.conversions.toLocaleString()}</td>
                  <td class="numeric">{money(row.revenue)}</td>
                  <td class="numeric">{(report.searchCrawls[row.name] ?? 0).toLocaleString()}</td>
                  <td><code>{row.topPages[0]?.path ?? '—'}</code></td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">No search engine referrals in this period.</p>
      {/if}
    </div>
  </div>

  <div class="ai-unknowns">
    <h3><CircleHelp size={15} aria-hidden="true" /> Unknowns and limits</h3>
    <ul>
      {#if report.unknowns.unattributedAiCrawls.length}
        <li>
          Unattributed AI crawlers (not tied to one assistant):
          {report.unknowns.unattributedAiCrawls.map((c) => `${c.name} (${c.crawls.toLocaleString()})`).join(', ')}.
        </li>
      {/if}
      {#if report.unknowns.otherAiReferralSessions}
        <li>{plural(report.unknowns.otherAiReferralSessions, 'session')} from other AI assistants (DeepSeek, You.com, Poe, …).</li>
      {/if}
      <li>
        Possible lost referrers: {plural(report.unknowns.directDeepLinkSessions, 'direct session')}
        landed on a deep page out of
        {report.unknowns.directSessions.toLocaleString()} direct. Some may be AI-app visits with the referrer stripped;
        they are not counted as AI.
      </li>
      {#each report.limits as limit (limit)}<li>{limit}</li>{/each}
    </ul>
  </div>
</section>

<style>
  .ai-visibility h3 {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.95rem;
    margin: 1.25rem 0 0.5rem;
  }
  .badge {
    display: inline-block;
    margin-left: 0.4rem;
    padding: 0.05rem 0.45rem;
    border-radius: 999px;
    font-size: 0.72rem;
    font-weight: 600;
  }
  .badge.warn {
    background: color-mix(in srgb, #d97706 16%, transparent);
    color: #b45309;
  }
  .small {
    display: block;
    font-size: 0.75rem;
  }
  .ai-unknowns ul {
    margin: 0;
    padding-left: 1.1rem;
    font-size: 0.85rem;
    line-height: 1.5;
  }
</style>
