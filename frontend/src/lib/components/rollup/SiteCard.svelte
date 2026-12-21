<script lang="ts">
  import { ArrowRight, Settings } from '@lucide/svelte';
  import type { Site } from '#lib/api.ts';
  import { appHref, compareText, periodText, type DateRange } from '#lib/app-routes.ts';
  import { avatarHue, compactNumber, duration, trendPaths } from '#lib/ui.ts';
  import SiteIcon from '../SiteIcon.svelte';
  import ChangeBadge from './ChangeBadge.svelte';
  import { formatMoney } from '#lib/comparison.ts';

  let {
    site,
    range,
    apiBase,
    pending = false,
    showRevenue = false
  }: { site: Site; range: DateRange; apiBase?: string; pending?: boolean; showRevenue?: boolean } = $props();

  const overview = $derived(site.overview);
  const trend = $derived(overview?.trend ?? []);
  const values = $derived(trend.map((point) => point.visitors));
  // A single day is drawn hour by hour (its one daily point would be a flat line). The x-axis
  // spans the whole day and the line stops at the latest hour that has started.
  const hourly = $derived(overview?.hourly);
  const hourText = (hour: number) => new Date(2000, 0, 1, hour).toLocaleTimeString(undefined, { hour: 'numeric' });
  // Trend dates are calendar days: read them as local midnight, not UTC, so they keep their day.
  const dayText = (date: string) => new Date(`${date}T00:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  const points = $derived<Array<{ when: string; visitors: number | null }>>(
    hourly
      ? hourly.map((point) => ({ when: `at ${hourText(point.hour)}`, visitors: point.visitors }))
      : trend.map((point) => ({ when: `on ${dayText(point.date)}`, visitors: point.visitors }))
  );
  const present = $derived(points.filter((point): point is { when: string; visitors: number } => point.visitors !== null));
  const lineWidth = $derived(points.length < 2 ? 300 : (Math.max(0, present.length - 1) / (points.length - 1)) * 300);
  // In the day's first hour a single point would be a zero-length line, so draw it across that hour.
  const paths = $derived(
    present.length === 1 && points.length > 1
      ? trendPaths([present[0].visitors, present[0].visitors], 300 / (points.length - 1), 60)
      : trendPaths(present.map((point) => point.visitors), lineWidth, 60)
  );
  // No overview means the request failed: show that as unavailable, not as a quiet site.
  // While stats are still loading, the card shows a placeholder instead.
  const unavailable = $derived(!overview && !pending);
  const quiet = $derived(!!overview && overview.visitors === 0 && values.every((value) => value === 0));
  const muted = $derived(quiet || unavailable || pending);
  const peak = $derived(
    present.reduce<{ when: string; visitors: number } | null>(
      (best, point) => (!best || point.visitors > best.visitors ? point : best),
      null
    )
  );
  const online = $derived(overview?.currentOnline ?? 0);
  const href = $derived(appHref(site.id, quiet ? 'settings' : 'overview', range));
  // The count is the period's own total; a peak is added only when a drawn point has visitors.
  const chartLabel = $derived(
    (overview?.visitors ?? 0) > 0
      ? `${site.name}: ${overview?.visitors} visitors ${periodText(range.period)}${peak && peak.visitors > 0 ? `, peaking at ${peak.visitors} ${peak.when}` : ''}`
      : `${site.name}: no visitors ${periodText(range.period)}`
  );
</script>

<a class="site-card-v2" class:quiet class:pending aria-busy={pending} {href} style={`--hue:${avatarHue(site.domain)}`}>
  <header>
    <SiteIcon {site} size={38} {apiBase} />
    <span class="name">
      <strong title={site.name}>{site.name}</strong>
      {#if site.name.toLowerCase() !== site.domain.toLowerCase()}<small>{site.domain}</small>{/if}
    </span>
    {#if online > 0}
      <span class="online active"><i aria-hidden="true"></i>{online} online</span>
    {/if}
  </header>

  <div class="headline">
    <strong>{unavailable || pending ? '—' : compactNumber(overview?.visitors ?? 0)}</strong>
    <span>visitors</span>
    {#if !muted}<ChangeBadge change={overview?.change} label={compareText(range)} />{/if}
  </div>

  {#if pending}
    <div class="empty-chart loading-chart" aria-hidden="true"></div>
  {:else if unavailable}
    <div class="empty-chart">
      <span>Stats unavailable</span>
      <span class="hint-muted">Couldn’t load this site’s overview. It will retry shortly.</span>
    </div>
  {:else if quiet}
    <div class="empty-chart">
      <span>No visits {periodText(range.period)}</span>
      <span class="hint"><Settings size={13} aria-hidden="true" /> Check installation</span>
    </div>
  {:else}
    <svg class="chart" viewBox="0 0 300 60" preserveAspectRatio="none" role="img" aria-label={chartLabel}>
      <defs>
        <linearGradient id={`trend-${site.id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="var(--accent)" stop-opacity=".32" />
          <stop offset="1" stop-color="var(--accent)" stop-opacity="0" />
        </linearGradient>
      </defs>
      <path class="area" d={paths.area} fill={`url(#trend-${site.id})`} />
      <path class="line" d={paths.line} />
    </svg>
  {/if}

  <dl>
    <div><dt>Page views</dt><dd>{unavailable || pending ? '—' : compactNumber(overview?.pageViews ?? 0)}</dd></div>
    <div><dt>Bounce rate</dt><dd>{muted ? '—' : `${Math.round(overview?.bounceRate ?? 0)}%`}</dd></div>
    <div><dt>Avg. visit</dt><dd>{muted ? '—' : duration(overview?.avgDuration ?? 0)}</dd></div>
  </dl>

  {#if showRevenue && overview?.revenue?.length}
    <p class="revenue">
      <span>Revenue</span>
      {#each overview.revenue as item (item.currency ?? '')}<strong>{formatMoney(item.current, item.currency)}</strong>{/each}
    </p>
  {/if}

  <span class="open" aria-hidden="true">{quiet ? 'Set up tracking' : 'Open dashboard'} <ArrowRight size={14} /></span>
</a>

<style>
  .site-card-v2 {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 20px 20px 16px;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: var(--surface);
    box-shadow: var(--shadow);
    color: inherit;
    text-decoration: none;
    overflow: hidden;
    transition: transform 0.2s ease, border-color 0.2s ease, box-shadow 0.2s ease;
  }
  .site-card-v2::before {
    content: '';
    position: absolute;
    inset: 0 0 auto;
    height: 3px;
    background: linear-gradient(90deg, hsl(var(--hue) 70% 55%), var(--accent));
    opacity: 0;
    transition: opacity 0.2s ease;
  }
  .site-card-v2:hover,
  .site-card-v2:focus-visible {
    transform: translateY(-3px);
    border-color: color-mix(in srgb, var(--accent) 45%, var(--line));
    box-shadow: 0 18px 40px -18px rgba(0, 0, 0, 0.45);
  }
  .site-card-v2:hover::before,
  .site-card-v2:focus-visible::before {
    opacity: 1;
  }
  .site-card-v2:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .name {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .name strong {
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name small {
    color: var(--muted);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .online {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 9px;
    border-radius: 999px;
    border: 1px solid var(--line);
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
  }
  .online i {
    position: relative;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--muted) 60%, transparent);
  }
  .online.active {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 35%, var(--line));
    background: color-mix(in srgb, var(--accent) 9%, transparent);
  }
  .online.active i {
    background: var(--accent);
  }
  .online.active i::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: 50%;
    background: var(--accent);
    animation: ping 1.8s ease-out infinite;
  }
  @keyframes ping {
    from { transform: scale(1); opacity: 0.7; }
    to { transform: scale(2.8); opacity: 0; }
  }
  .headline {
    display: flex;
    align-items: baseline;
    gap: 8px;
    flex-wrap: wrap;
  }
  .headline strong {
    font: 800 34px/1 var(--display);
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
  }
  .headline > span:not(:last-child) {
    color: var(--muted);
    font-size: 13px;
  }
  .headline :global(.change) {
    align-self: center;
    margin-left: auto;
  }
  .chart {
    display: block;
    width: 100%;
    height: 64px;
    overflow: visible;
  }
  .line {
    fill: none;
    stroke: var(--accent);
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }
  .empty-chart {
    display: grid;
    place-content: center;
    gap: 4px;
    height: 64px;
    border: 1px dashed var(--line);
    border-radius: 10px;
    color: var(--muted);
    font-size: 13px;
    text-align: center;
  }
  .loading-chart {
    border-style: solid;
    background: color-mix(in srgb, var(--line) 45%, transparent);
    animation: card-pulse 1.4s ease-in-out infinite;
  }
  @keyframes card-pulse {
    50% {
      opacity: 0.45;
    }
  }
  .empty-chart .hint-muted {
    font-size: 12px;
  }
  .empty-chart .hint {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    color: var(--accent);
    font-weight: 600;
    font-size: 12px;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    margin: 0;
    padding-top: 14px;
    border-top: 1px solid var(--line);
  }
  dt {
    color: var(--muted);
    font-size: 11px;
    margin-bottom: 3px;
  }
  dd {
    margin: 0;
    font: 700 15px var(--display);
    font-variant-numeric: tabular-nums;
  }
  .revenue {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
    margin: 0;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .revenue span {
    color: var(--muted);
    font-size: 11px;
  }
  .open {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    transition: color 0.2s ease, gap 0.2s ease;
  }
  .site-card-v2:hover .open {
    color: var(--accent);
    gap: 8px;
  }
  @media (prefers-reduced-motion: reduce) {
    .site-card-v2,
    .site-card-v2:hover {
      transform: none;
    }
    .online.active i::after {
      animation: none;
    }
  }
</style>
