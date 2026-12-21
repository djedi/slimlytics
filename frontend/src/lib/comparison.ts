import type { Site, SiteRevenue } from './api';

/**
 * One site in the portfolio comparison. Numbers are null when they are unknown: `missing`
 * means the site's stats failed to load, and `change` is null when there is no comparison
 * period to measure against. Unknown values are never shown or summed as zeros.
 */
export interface ComparisonRow {
  site: Site;
  missing: boolean;
  visitors: number | null;
  previousVisitors: number | null;
  pageViews: number | null;
  /** Visitors gained (or lost, when negative) since the comparison period. */
  delta: number | null;
  /** Percent change, or null without previous visitors. */
  change: number | null;
  /** Visitors lost since the comparison period: the traffic there is to win back. */
  opportunity: number | null;
  revenue: SiteRevenue[];
  trend: Array<number | null>;
}

export type PortfolioLayout = 'cards' | 'table';
export type SortKey = 'name' | 'visitors' | 'delta' | 'change' | 'pageViews' | 'revenue' | 'opportunity';
export type SortDirection = 'asc' | 'desc';

export interface RevenueTotal extends SiteRevenue {
  /** How many sites recorded revenue in this currency. */
  sites: number;
}

export function comparisonRows(sites: Site[]): ComparisonRow[] {
  const trends = new Map(overlaySeries(sites).series.map(item => [item.id, item.values]));
  return sites.map((site) => {
    const overview = site.overview;
    if (!overview) {
      return { site, missing: true, visitors: null, previousVisitors: null, pageViews: null, delta: null, change: null, opportunity: null, revenue: [], trend: [] };
    }
    const previous = overview.previousVisitors ?? null;
    const delta = previous === null ? null : overview.visitors - previous;
    const change = previous ? Number((((overview.visitors - previous) / previous) * 100).toFixed(1)) : null;
    return {
      site,
      missing: false,
      visitors: overview.visitors,
      previousVisitors: previous,
      pageViews: overview.pageViews,
      delta,
      change: Object.is(change, -0) ? 0 : change,
      opportunity: delta === null ? null : Math.max(0, -delta),
      revenue: overview.revenue ?? [],
      trend: trends.get(site.id) ?? []
    };
  });
}

/** True once any site has a comparison period with visitors, so "lost visitors" means something. */
export function opportunityAvailable(rows: ComparisonRow[]): boolean {
  return rows.some((row) => (row.previousVisitors ?? 0) > 0);
}

const currencyOrder = (a: string | null, b: string | null) =>
  a === b ? 0 : a === null ? 1 : b === null ? -1 : a.localeCompare(b);

/** Portfolio revenue per currency; amounts in different currencies are never added together. */
export function revenueTotals(rows: ComparisonRow[]): RevenueTotal[] {
  const totals = new Map<string | null, RevenueTotal>();
  for (const row of rows) {
    for (const item of row.revenue) {
      const total = totals.get(item.currency) ?? { currency: item.currency, current: 0, previous: 0, sites: 0 };
      total.current += item.current;
      total.previous += item.previous;
      total.sites += 1;
      totals.set(item.currency, total);
    }
  }
  return [...totals.values()].sort((a, b) => currencyOrder(a.currency, b.currency));
}

/** Prefer the most common currency, keeping code order for ties. */
export function primaryCurrency(rows: ComparisonRow[]): string | null | undefined {
  const [first] = revenueTotals(rows).sort((a, b) => b.sites - a.sites);
  return first?.currency;
}

export function formatMoney(value: number, currency: string | null): string {
  if (currency) {
    try {
      return new Intl.NumberFormat(undefined, { style: 'currency', currency }).format(value);
    } catch {
      // Fall through for codes the browser does not know.
    }
  }
  const amount = new Intl.NumberFormat(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(value);
  return currency ? `${amount} ${currency}` : `${amount} (no currency)`;
}

function sortValue(row: ComparisonRow, key: Exclude<SortKey, 'name'>, currency?: string | null): number | null {
  if (key === 'revenue') {
    if (row.missing) return null;
    return row.revenue.find((item) => item.currency === (currency ?? null))?.current ?? null;
  }
  return row[key];
}

/**
 * Sorted rows. Sites without a value (no stats, or no comparison period) always come last,
 * whichever the direction, followed by sites whose stats failed to load.
 */
export function sortRows(rows: ComparisonRow[], key: SortKey, direction: SortDirection, currency?: string | null): ComparisonRow[] {
  const sign = direction === 'asc' ? 1 : -1;
  const byName = (a: ComparisonRow, b: ComparisonRow) => a.site.name.localeCompare(b.site.name);
  if (key === 'name') return [...rows].sort((a, b) => sign * byName(a, b));
  const rank = (row: ComparisonRow, value: number | null) => (row.missing ? 2 : value === null ? 1 : 0);
  return [...rows].sort((a, b) => {
    const va = sortValue(a, key, currency);
    const vb = sortValue(b, key, currency);
    return rank(a, va) - rank(b, vb) || (va !== null && vb !== null ? sign * (va - vb) : 0) || byName(a, b);
  });
}

export interface OverlaySeries {
  id: string;
  name: string;
  values: Array<number | null>;
  /** Days in the shared axis this site has no data for (drawn as gaps). */
  missingDays: number;
}

/**
 * Daily visitors for several sites on one shared date axis. Sites in different timezones can
 * have shifted calendars, so a day one site lacks is a gap (null), not a zero.
 */
export function overlaySeries(sites: Site[]): { dates: string[]; series: OverlaySeries[] } {
  const loaded = sites.filter((site) => site.overview);
  const dates = [...new Set(loaded.flatMap((site) => site.overview!.trend.map((point) => point.date)))].sort();
  // Include interior days absent from every series, not just one site.
  if (dates.length > 1) {
    const last = dates.at(-1)!;
    const cursor = new Date(dates[0]);
    dates.length = 0;
    while (Number.isFinite(cursor.getTime()) && cursor.toISOString().slice(0, 10) <= last && dates.length < 3660) {
      dates.push(cursor.toISOString().slice(0, 10));
      cursor.setUTCDate(cursor.getUTCDate() + 1);
    }
  }
  const series = loaded.map((site) => {
    const byDate = new Map(site.overview!.trend.map((point) => [point.date, point.visitors]));
    const values = dates.map((date) => byDate.get(date) ?? null);
    return { id: site.id, name: site.name, values, missingDays: values.filter((value) => value === null).length };
  });
  return { dates, series };
}
