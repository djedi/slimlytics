<script lang="ts">
  import type { Snippet } from 'svelte';
  import {
    attentionHref,
    attentionState,
    evidenceText,
    kindLabels,
    partialReasons,
    scopeAttention,
    type AttentionDays,
    type AttentionFinding,
    type AttentionReport,
    type AttentionSort
  } from '#lib/attention.ts';
  import { compactNumber } from '#lib/ui.ts';

  let {
    load,
    membershipKey,
    siteIds = null,
    action
  }: {
    /** Replaces each finding's dashboard link, for example in the public demo. */
    action?: Snippet<[AttentionFinding]>;
    /** Fetches the report; errors are shown in place with a retry. */
    load: (days: AttentionDays, sort: AttentionSort) => Promise<AttentionReport>;
    /** Sites in the current portfolio view, or null for every site. */
    siteIds?: readonly string[] | null;
    membershipKey?: string;
  } = $props();

  let days = $state<AttentionDays>(7);
  let sort = $state<AttentionSort>('priority');
  let report = $state<AttentionReport | null>(null);
  let failed = $state(false);
  let attempt = $state(0);

  $effect(() => {
    const request = { days, sort, attempt, membershipKey };
    let stale = false;
    failed = false;
    report = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    async function refresh() {
      try {
        const value = await load(request.days, request.sort);
        if (stale) return;
        failed = !Array.isArray(value?.findings) || !Array.isArray(value?.partial);
        if (!failed) report = value;
      } catch {
        if (!stale) failed = true;
      } finally {
        // Schedule after settlement so slow portfolios never stack up polls.
        if (!stale) timer = setTimeout(refresh, 300_000);
      }
    }
    void refresh();
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  const scoped = $derived(report ? scopeAttention(report, siteIds) : null);
  const status = $derived(scoped ? attentionState(scoped) : null);
</script>

<section class="attention" aria-labelledby="attention-heading">
  <div class="attention-head">
    <h3 id="attention-heading">Needs attention</h3>
    <label
      ><span>Period</span><select bind:value={days} aria-label="Attention period"
        ><option value={7}>Last 7 full days</option><option value={14}>Last 14 full days</option><option value={28}
          >Last 28 full days</option
        ></select
      ></label
    >
    <label
      ><span>Sort by</span><select bind:value={sort} aria-label="Sort attention items"
        ><option value="priority">Priority</option><option value="opportunity">Opportunity</option></select
      ></label
    >
  </div>
  {#if failed}
    <p class="note" role="alert">
      Couldn’t check your sites. <button type="button" class="link" onclick={() => attempt++}>Retry</button>
    </p>
  {:else if !scoped}
    <p class="note" role="status">Checking your sites…</p>
  {:else}
    {#if status === 'quiet'}
      <p class="note quiet" role="status">All quiet: nothing unusual across {scoped.sitesChecked} sites in the last {scoped.days} days.</p>
    {:else if status === 'partial'}
      <p class="note" role="status">Nothing unusual among the sites that could be checked.</p>
    {/if}
    {#if scoped.findings.length}
      <ol class="findings">
        {#each scoped.findings as finding (`${finding.siteId}:${finding.kind}:${finding.title}`)}
          <li class="finding {finding.severity}">
            <div class="meta">
              <span class="badge">{kindLabels[finding.kind]}</span>
              <span class="site">{finding.siteName}</span>
              {#if finding.opportunity > 0}<span class="stake" title="Visitors or conversions at stake"
                  >{compactNumber(finding.opportunity)} at stake</span
                >{/if}
            </div>
            <strong>{finding.title}</strong>
            <p class="evidence">{evidenceText(finding)}</p>
            <p class="recommendation">{finding.recommendation}</p>
            {#if action}
              {@render action(finding)}
            {:else}
              <a href={attentionHref(finding)}>Open {finding.link.view}{finding.link.filter ? ` for ${finding.link.filter.value}` : ''}</a>
            {/if}
          </li>
        {/each}
      </ol>
    {/if}
    {#if scoped.partial.length}
      <details class="partial">
        <summary>Partial data: {scoped.partial.length} {scoped.partial.length === 1 ? 'site' : 'sites'} not fully checked</summary>
        <ul>
          {#each scoped.partial as item (item.siteId)}
            <li>{item.siteName}: {partialReasons[item.reason]}</li>
          {/each}
        </ul>
      </details>
    {/if}
  {/if}
</section>

<style>
  .attention {
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 14px 16px;
    margin-bottom: 16px;
  }
  .attention-head {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: center;
  }
  .attention-head h3 {
    margin: 0 auto 0 0;
  }
  .attention-head label {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-size: 13px;
  }
  .findings {
    list-style: none;
    padding: 0;
    margin: 12px 0 0;
    display: grid;
    gap: 10px;
  }
  .finding {
    overflow-wrap: anywhere;
    min-width: 0;
    border-left: 4px solid var(--muted);
    padding: 6px 10px;
  }
  .finding.high {
    border-color: var(--red);
  }
  .finding.medium {
    border-color: var(--amber, #c98a00);
  }
  .meta {
    display: flex;
    gap: 8px;
    font-size: 12px;
    color: var(--muted);
  }
  .badge {
    font-weight: 700;
  }
  .evidence,
  .recommendation {
    margin: 2px 0;
    font-size: 13px;
  }
  .note {
    margin: 10px 0 0;
    color: var(--muted);
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
  }
  .partial {
    margin-top: 10px;
    font-size: 13px;
  }
</style>
