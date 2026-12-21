import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Site, SiteOverview } from '../src/lib/api';
import { portfolioTotals } from '../src/lib/ui';
import {
  comparisonRows,
  formatMoney,
  opportunityAvailable,
  overlaySeries,
  revenueTotals,
  sortRows
} from '../src/lib/comparison';
import ComparisonTable from '../src/lib/components/rollup/ComparisonTable.svelte';
import OverlayChart from '../src/lib/components/rollup/OverlayChart.svelte';
import ViewToggle from '../src/lib/components/rollup/ViewToggle.svelte';
import SiteCard from '../src/lib/components/rollup/SiteCard.svelte';

const id = () => crypto.randomUUID();
const day = (n: number) => `2026-12-0${n}`;
const overview = (visitors: number, previous: number | undefined, extra: Partial<SiteOverview> = {}): SiteOverview => ({
  visitors,
  previousVisitors: previous,
  sessions: 0,
  pageViews: visitors * 2,
  bounceRate: 40,
  avgDuration: 60,
  change: previous ? ((visitors - previous) / previous) * 100 : 0,
  currentOnline: 0,
  trend: [1, 2, 3].map((n) => ({ date: day(n), visitors: Math.round(visitors / 3), pageViews: 0 })),
  ...extra
});
const site = (name: string, data?: SiteOverview): Site => ({
  id: id(),
  name,
  domain: `${name.toLowerCase()}.example.test`,
  writeKey: id(),
  antiAdblockServer: 'caddy',
  antiAdblockJsPath: '/a.js',
  antiAdblockBeaconPath: '/b',
  overview: data
});

const shop = site('Shop', overview(90, 100, { revenue: [
  { currency: 'EUR', current: 70, previous: 0 },
  { currency: 'USD', current: 15, previous: 3 },
  { currency: null, current: 2, previous: 0 }
] }));
const blog = site('Blog', overview(60, 30, { revenue: [{ currency: 'USD', current: 5, previous: 5 }] }));
const fresh = site('Fresh', overview(10, 0));
const broken = site('Broken');
const sites = [shop, blog, fresh, broken];

describe('portfolio comparison helpers', () => {
  it('builds one row per site with deltas, and marks missing periods instead of inventing zeros', () => {
    const rows = comparisonRows(sites);
    const by = (name: string) => rows.find((row) => row.site.name === name)!;
    expect(by('Shop')).toMatchObject({ visitors: 90, previousVisitors: 100, delta: -10, change: -10, missing: false });
    expect(by('Blog')).toMatchObject({ delta: 30, change: 100 });
    // No previous visitors: the change percent is unknown, not 0% or infinite.
    expect(by('Fresh')).toMatchObject({ delta: 10, change: null });
    // A failed overview is missing, and has no numbers at all.
    expect(by('Broken')).toMatchObject({ missing: true, visitors: null, delta: null, change: null });
  });

  it('reconciles row totals with the headline portfolio totals', () => {
    const rows = comparisonRows(sites);
    const totals = portfolioTotals(sites.map((item) => item.overview));
    expect(rows.reduce((sum, row) => sum + (row.visitors ?? 0), 0)).toBe(totals.visitors);
    expect(rows.reduce((sum, row) => sum + (row.pageViews ?? 0), 0)).toBe(totals.pageViews);
  });

  it('keeps currencies separate and puts revenue without a currency in its own bucket', () => {
    const totals = revenueTotals(comparisonRows(sites));
    expect(totals).toEqual([
      { currency: 'EUR', current: 70, previous: 0, sites: 1 },
      { currency: 'USD', current: 20, previous: 8, sites: 2 },
      { currency: null, current: 2, previous: 0, sites: 1 }
    ]);
    expect(formatMoney(1234.5, 'USD')).toMatch(/\$1,234\.50|US\$1,234\.50/);
    expect(formatMoney(2, null)).toBe('2.00 (no currency)');
    // An unknown code must not throw.
    expect(formatMoney(3, 'ZZZ')).toContain('3');
  });

  it('sorts by any column in both directions, keeping missing values last', () => {
    const rows = comparisonRows(sites);
    const names = (key: Parameters<typeof sortRows>[1], dir: 'asc' | 'desc', currency?: string | null) =>
      sortRows(rows, key, dir, currency).map((row) => row.site.name);
    expect(names('visitors', 'desc')).toEqual(['Shop', 'Blog', 'Fresh', 'Broken']);
    expect(names('visitors', 'asc')).toEqual(['Fresh', 'Blog', 'Shop', 'Broken']);
    expect(names('delta', 'desc')).toEqual(['Blog', 'Fresh', 'Shop', 'Broken']);
    expect(names('change', 'asc')).toEqual(['Shop', 'Blog', 'Fresh', 'Broken']);
    expect(names('revenue', 'desc', 'USD')).toEqual(['Shop', 'Blog', 'Fresh', 'Broken']);
    expect(names('revenue', 'asc', 'USD')).toEqual(['Blog', 'Shop', 'Fresh', 'Broken']);
    expect(names('name', 'asc')).toEqual(['Blog', 'Broken', 'Fresh', 'Shop']);
  });

  it('offers the opportunity sort only when a comparison period exists, ranking the largest losses first', () => {
    const rows = comparisonRows(sites);
    expect(opportunityAvailable(rows)).toBe(true);
    expect(sortRows(rows, 'opportunity', 'desc').map((row) => row.site.name)[0]).toBe('Shop');
    expect(opportunityAvailable(comparisonRows([fresh, broken]))).toBe(false);
  });

  it('aligns overlay series by date and leaves gaps for days a site has no data', () => {
    const late = site('Late', overview(30, 10, { trend: [{ date: day(2), visitors: 4, pageViews: 0 }, { date: day(3), visitors: 6, pageViews: 0 }] }));
    const { dates, series } = overlaySeries([shop, late, broken]);
    expect(dates).toEqual([day(1), day(2), day(3)]);
    expect(series.map((item) => item.name)).toEqual(['Shop', 'Late']);
    expect(series[1].values).toEqual([null, 4, 6]);
    expect(series[1].missingDays).toBe(1);
  });
});

describe('portfolio comparison components', () => {
  afterEach(() => {
    cleanup();
    localStorage.clear();
  });

  it('toggles between cards and table with pressed state', async () => {
    const onchange = vi.fn();
    render(ViewToggle, { value: 'cards', onchange });
    const group = screen.getByRole('group', { name: 'Layout' });
    expect(within(group).getByRole('button', { name: 'Cards' })).toHaveAttribute('aria-pressed', 'true');
    await fireEvent.click(within(group).getByRole('button', { name: 'Table' }));
    expect(onchange).toHaveBeenCalledWith('table');
  });

  it('renders an accessible sortable table with sparklines, revenue per currency and reconciled totals', async () => {
    render(ComparisonTable, { sites, range: { period: 28, compare: 'previous' }, showRevenue: true });
    const table = screen.getByRole('table', { name: /Site comparison/ });
    const visitorsHeader = within(table).getByRole('columnheader', { name: /^Visitors/ });
    expect(visitorsHeader).toHaveAttribute('aria-sort', 'descending');
    const bodyRows = within(table).getAllByRole('row').slice(1, -1);
    expect(bodyRows[0]).toHaveTextContent('Shop');
    expect(within(bodyRows[0]).getByRole('img', { name: /Shop visitors trend/ })).toBeInTheDocument();
    // Revenue currencies stay separate.
    expect(bodyRows[0]).toHaveTextContent('€70.00');
    expect(bodyRows[0]).toHaveTextContent('2.00 (no currency)');
    // Missing comparison and missing stats are labelled.
    expect(within(table).getByRole('row', { name: /Fresh/ })).toHaveTextContent('No prior data');
    expect(within(table).getByRole('row', { name: /Broken/ })).toHaveTextContent('Stats unavailable');
    // Footer totals match the per-site rows.
    const footer = within(table).getAllByRole('row').at(-1)!;
    expect(footer).toHaveTextContent('160');
    expect(footer).toHaveTextContent('$20.00');
    expect(footer).toHaveTextContent('€70.00');
    expect(footer).toHaveTextContent('Excludes 1 site whose stats couldn’t load');

    await fireEvent.click(within(visitorsHeader).getByRole('button'));
    expect(visitorsHeader).toHaveAttribute('aria-sort', 'ascending');
    expect(within(table).getAllByRole('row')[1]).toHaveTextContent('Fresh');

    await fireEvent.click(within(table).getByRole('button', { name: /Opportunity/ }));
    expect(within(table).getAllByRole('row')[1]).toHaveTextContent('Shop');
  });

  it('draws isolated observations and preserves gaps in both charts', () => {
    const sparse = site('Sparse', overview(2, undefined, { trend: [1, 3].map(n => ({ date: day(n), visitors: 1, pageViews: 1 })) }));
    render(OverlayChart, { sites: [sparse] });
    render(ComparisonTable, { sites: [sparse], range: { period: 28, compare: 'previous' } });
    expect(screen.getByText(/Gaps mark/)).toBeInTheDocument();
    for (const chart of screen.getAllByRole('img')) expect(chart.querySelectorAll('circle')).toHaveLength(2);
    expect(document.querySelector('tfoot td:nth-child(4)')).toHaveTextContent('—');
  });

  it('hides revenue when revenue visibility is off', () => {
    render(ComparisonTable, { sites, range: { period: 28, compare: 'previous' }, showRevenue: false });
    expect(screen.queryByRole('columnheader', { name: /Revenue/ })).not.toBeInTheDocument();
    expect(document.body).not.toHaveTextContent('€70.00');
  });

  it('omits the opportunity sort when no site has a comparison period', () => {
    render(ComparisonTable, { sites: [fresh], range: { period: 28, compare: 'previous' }, showRevenue: false });
    expect(screen.queryByRole('button', { name: /Opportunity/ })).not.toBeInTheDocument();
  });

  it('overlays chosen sites on one chart and lets users change the selection', async () => {
    render(OverlayChart, { sites });
    const chart = screen.getByRole('img', { name: /Visitors by day for Shop, Blog, Fresh/ });
    expect(chart.querySelectorAll('path.series')).toHaveLength(3);
    await fireEvent.click(screen.getByRole('checkbox', { name: 'Blog' }));
    expect(screen.getByRole('img', { name: /Visitors by day for Shop, Fresh/ }).querySelectorAll('path.series')).toHaveLength(2);
    // A site with no stats can't be overlaid, and says so.
    expect(screen.getByRole('checkbox', { name: /Broken/ })).toBeDisabled();
  });

  it('shows each currency separately on a site card when revenue is visible', () => {
    render(SiteCard, { site: shop, range: { period: 28, compare: 'previous' }, showRevenue: true });
    expect(document.body).toHaveTextContent('€70.00');
    expect(document.body).toHaveTextContent('$15.00');
    cleanup();
    render(SiteCard, { site: shop, range: { period: 28, compare: 'previous' } });
    expect(document.body).not.toHaveTextContent('€70.00');
  });
});
