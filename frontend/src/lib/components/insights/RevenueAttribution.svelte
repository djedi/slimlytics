<script lang="ts">
  import type { RevenueAttributionReport, RevenueChannel } from '#lib/api.ts';

  let {
    report,
    canEdit,
    onToggle,
    loadFailed = false,
    onRetry
  }: {
    report: RevenueAttributionReport | null;
    canEdit: boolean;
    onToggle: (enabled: boolean) => Promise<void>;
    loadFailed?: boolean;
    onRetry?: () => void;
  } = $props();

  const labels: Record<RevenueChannel, string> = {
    ai: 'AI assistants',
    search: 'Search',
    direct: 'Direct',
    other: 'Other referrals',
    unknown: 'Unknown'
  };
  let saving = $state(false);
  let failed = $state(false);

  const money = (value: number, currency: string) =>
    value.toLocaleString('en-US', { style: 'currency', currency, minimumFractionDigits: 2, maximumFractionDigits: 4 });
  const count = (value: number | null) => (value === null ? '—' : value.toLocaleString());

  async function toggle() {
    if (!report) return;
    saving = true;
    failed = false;
    try {
      await onToggle(!report.enabled);
    } catch {
      failed = true;
    } finally {
      saving = false;
    }
  }
</script>

{#if loadFailed}
  <div class="panel insight-section" role="alert">
    Revenue by channel could not be loaded.
    {#if report}Showing the last successful report.{/if}
    <button class="secondary button" onclick={onRetry}>Retry</button>
  </div>
{/if}
{#if report}
<section class="panel insight-section revenue-attribution" aria-labelledby="revenue-attribution-title">
  <div class="panel-head">
    <div>
      <h2 id="revenue-attribution-title">Revenue by channel</h2>
      <p class="panel-sub">
        Conversions and refunds your server reports, credited to the visitor's landing channel on this site.
        {#if !report.enabled}
          First-party attribution is off for this site, so new conversions are recorded as Unknown.
        {/if}
      </p>
    </div>
    {#if canEdit}
      <button class="secondary button" disabled={saving} onclick={() => void toggle()}>
        {report.enabled ? 'Disable attribution' : 'Enable attribution'}
      </button>
    {/if}
  </div>

  {#if failed}<p role="alert">Could not update attribution. Please try again.</p>{/if}
  {#if report.byCurrency.length === 0}
    <p class="empty">No server-reported conversions in this period. See the conversion webhook in the docs.</p>
  {/if}

  {#each report.byCurrency as group (group.currency)}
    <div class="table-wrap">
      <table aria-label={`Revenue by channel in ${group.currency}`}>
        <caption>{group.currency}</caption>
        <thead>
          <tr>
            <th scope="col">Channel</th>
            <th scope="col">Visitors</th>
            <th scope="col">Customers</th>
            <th scope="col">Conversions</th>
            <th scope="col">Gross</th>
            <th scope="col">Refunds</th>
            <th scope="col">Net revenue</th>
            <th scope="col">Per visitor</th>
          </tr>
        </thead>
        <tbody>
          {#each group.channels as row (row.channel)}
            <tr>
              <th scope="row">{labels[row.channel]}</th>
              <td>{count(row.visitors)}</td>
              <td>{count(row.customers)}</td>
              <td>{count(row.conversions)}</td>
              <td>{money(row.grossRevenue, group.currency)}</td>
              <td>{row.refunds ? `−${money(row.refunds, group.currency)}` : '—'}</td>
              <td>{money(row.netRevenue, group.currency)}</td>
              <td>{row.revenuePerVisitor === null ? '—' : money(row.revenuePerVisitor, group.currency)}</td>
            </tr>
          {/each}
        </tbody>
        <tfoot>
          <tr>
            <th scope="row">All channels</th>
            <td>{count(group.total.visitors)}</td>
            <td>{count(group.total.customers)}</td>
            <td>{count(group.total.conversions)}</td>
            <td>{money(group.total.grossRevenue, group.currency)}</td>
            <td>{group.total.refunds ? `−${money(group.total.refunds, group.currency)}` : '—'}</td>
            <td>{money(group.total.netRevenue, group.currency)}</td>
            <td>{group.total.revenuePerVisitor === null ? '—' : money(group.total.revenuePerVisitor, group.currency)}</td>
          </tr>
        </tfoot>
      </table>
    </div>
    {#if group.events.length}
      <ul class="revenue-events" aria-label={`Conversions by goal in ${group.currency}`}>
        {#each group.events as event (event.eventName)}
          <li>
            <strong>{event.goal ?? event.eventName}</strong>
            {event.conversions.toLocaleString()} conversions · {money(event.netRevenue, group.currency)} net
          </li>
        {/each}
      </ul>
    {/if}
  {/each}

  <ul class="limits">
    {#each report.limits as limit (limit)}<li>{limit}</li>{/each}
  </ul>
</section>
{/if}
