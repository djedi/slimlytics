// URL scheme for the dashboard:
//   /app                    all sites
//   /app/{siteId}           a site's overview
//   /app/{siteId}/{view}    one panel, e.g. /app/{siteId}/spy
// A non-default date range is kept in ?days= (a shortcut or day count) or ?from=&to= (fixed dates),
// with ?compare=, so a copied link reproduces the view.

export const siteViews = [
  'overview',
  'insights',
  'spy',
  'pages',
  'referrers',
  'countries',
  'regions',
  'cities',
  'devices',
  'browsers',
  'operating-systems',
  'campaigns',
  'search',
  'bing',
  'visitors',
  'goals',
  'settings'
] as const;

export type SiteView = (typeof siteViews)[number];

/** A shortcut named by the calendar rather than a day count. */
export type NamedPeriod = 'today' | 'yesterday' | 'this-month' | 'last-month' | 'this-year';
/** Fixed inclusive dates picked on the calendar, as `YYYY-MM-DD..YYYY-MM-DD`. */
export type CustomPeriod = `${string}..${string}`;
/**
 * A date range: a named shortcut or the last N days ending today, both resolved against the
 * site's own calendar when loaded, or fixed custom dates. Every form is a string or number, so
 * a period can be compared and used in cache keys directly.
 */
export type Period = NamedPeriod | number | CustomPeriod;
/** What a range's metrics are compared against: the period just before it, or a week earlier. */
export type Compare = 'previous' | 'week';
export interface DateRange { period: Period; compare: Compare }

/** The earliest date any range may cover: links, typed dates, the calendar, and stepping agree. */
export const EARLIEST_DATE = '1970-01-01';
/** The API accepts at most 367 days (to - from <= 366). */
export const MAX_RANGE_DAYS = 367;
export const DEFAULT_RANGE: DateRange = { period: 28, compare: 'previous' };
export const periodOptions: readonly { value: Period; label: string }[] = [
  { value: 'today', label: 'Today' },
  { value: 'yesterday', label: 'Yesterday' },
  { value: 3, label: 'Last 3 days' },
  { value: 7, label: 'Last 7 days' },
  { value: 14, label: 'Last 14 days' },
  { value: 28, label: 'Last 28 days' },
  { value: 90, label: 'Last 90 days' },
  { value: 'this-month', label: 'This month' },
  { value: 'last-month', label: 'Last month' },
  { value: 'this-year', label: 'This year' },
  { value: 365, label: 'Last 365 days' }
];
const namedPeriods: readonly NamedPeriod[] = ['today', 'yesterday', 'this-month', 'last-month', 'this-year'];

// Calendar dates are plain YYYY-MM-DD strings; arithmetic runs at UTC midnight so no local
// clock change can move a date.
const DAY_MS = 864e5;
const dateMs = (date: string) => Date.parse(`${date}T00:00:00Z`);
/** `date` moved by `count` days. */
export function addDays(date: string, count: number) { return new Date(dateMs(date) + count * DAY_MS).toISOString().slice(0, 10); }
/** Days from `from` to `to`: 0 for the same date. */
export function daysBetween(from: string, to: string) { return Math.round((dateMs(to) - dateMs(from)) / DAY_MS); }
/** The first of the month `count` months after `date`'s month. */
export function addMonths(date: string, count: number) {
  const value = new Date(dateMs(date));
  return new Date(Date.UTC(value.getUTCFullYear(), value.getUTCMonth() + count, 1)).toISOString().slice(0, 10);
}
const endOfMonth = (date: string) => addDays(addMonths(date, 1), -1);
const startOfMonth = (date: string) => `${date.slice(0, 8)}01`;
/** Whether `value` is a real calendar date written as YYYY-MM-DD. */
export function isDate(value: string | null | undefined): value is string {
  return !!value && /^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(dateMs(value)) && new Date(dateMs(value)).toISOString().startsWith(value);
}
/** The viewer's own calendar date. */
function viewerToday() {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
}

/** A custom period covering two dates, in order. */
export function customPeriod(from: string, to: string): CustomPeriod { return from <= to ? `${from}..${to}` : `${to}..${from}`; }
export function isCustomPeriod(period: Period): period is CustomPeriod { return typeof period === 'string' && period.includes('..'); }
function customDates(period: CustomPeriod) { const [from, to] = period.split('..'); return { from, to }; }

/** The inclusive dates a period covers, given today's date on the calendar it is read in. */
export function periodDates(period: Period, today: string): { from: string; to: string } {
  if (isCustomPeriod(period)) return customDates(period);
  switch (period) {
    case 'today': return { from: today, to: today };
    case 'yesterday': return { from: addDays(today, -1), to: addDays(today, -1) };
    case 'this-month': return { from: startOfMonth(today), to: today };
    case 'last-month': { const from = addMonths(today, -1); return { from, to: endOfMonth(from) }; }
    case 'this-year': return { from: `${today.slice(0, 4)}-01-01`, to: today };
    default: return { from: addDays(today, 1 - period), to: today };
  }
}
/** Whether a period is one day long no matter when it is read. */
export function isSingleDay(period: Period) {
  if (isCustomPeriod(period)) { const { from, to } = customDates(period); return from === to; }
  return period === 'today' || period === 'yesterday';
}
/** Days a period spans. */
export function periodDays(period: Period, today = viewerToday()) { const { from, to } = periodDates(period, today); return daysBetween(from, to) + 1; }

const dayFormat = () => new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' });
const shortDayFormat = () => new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', timeZone: 'UTC' });
/** A date as "Nov 3, 2026". */
export function formatDate(date: string) { return dayFormat().format(dateMs(date)); }
/** Two dates as a compact range, e.g. "Nov 3 – 9, 2026". */
export function formatDateRange(from: string, to: string) {
  return from === to ? formatDate(from) : dayFormat().formatRange(dateMs(from), dateMs(to));
}
/** The period's name in the picker: "Last 7 days", "This month", or its dates. */
export function periodLabel(period: Period) {
  if (isCustomPeriod(period)) { const { from, to } = customDates(period); return formatDateRange(from, to); }
  return periodOptions.find((option) => option.value === period)?.label ?? `Last ${period} days`;
}
/** The period as a phrase: "today", "this month", "in the last 7 days", "on Nov 3, 2026". */
export function periodText(period: Period) {
  if (isCustomPeriod(period)) {
    const { from, to } = customDates(period);
    if (from === to) return `on ${formatDate(from)}`;
    return `from ${from.slice(0, 4) === to.slice(0, 4) ? shortDayFormat().format(dateMs(from)) : formatDate(from)} to ${formatDate(to)}`;
  }
  if (typeof period === 'number') return `in the last ${period} days`;
  return period.replace('-', ' ');
}
/** Choices for comparing a period; only a single day has a meaningful "same day last week". */
export function compareOptions(period: Period): readonly { value: Compare; label: string }[] {
  if (period === 'today') return [{ value: 'previous', label: 'vs. yesterday' }, { value: 'week', label: 'vs. same day last week' }];
  if (isSingleDay(period)) return [{ value: 'previous', label: 'vs. the day before' }, { value: 'week', label: 'vs. same day last week' }];
  return [{ value: 'previous', label: 'vs. previous period' }];
}
/**
 * What a range's change badges compare against, e.g. "vs. yesterday at this time". While the
 * day is in progress (Today, or today picked on the calendar) the API cuts the comparison off
 * at the same time of day, so the text says so.
 */
export function compareText({ period, compare }: DateRange, today = viewerToday()) {
  const earlier = compare === 'week' ? 'same day last week' : period === 'today' ? 'yesterday' : isSingleDay(period) ? 'the day before' : 'previous period';
  const inProgress = period === 'today' || (isCustomPeriod(period) && isSingleDay(period) && customDates(period).from === today);
  return `vs. ${earlier}${inProgress ? ' at this time' : ''}`;
}
/** A stable key for caching data loaded for a range. */
export function rangeKey(range: DateRange) { return `${range.period}:${range.compare}`; }

/** The simplest period for two dates: a rolling shortcut when they end today, else fixed dates. */
function settle(from: string, to: string, today: string, unit: 'day' | 'month' | 'year'): Period {
  if (to === today) {
    if (unit === 'month' && from === startOfMonth(today)) return 'this-month';
    if (unit === 'year' && from === `${today.slice(0, 4)}-01-01`) return 'this-year';
    if (from === today) return 'today';
    const days = daysBetween(from, to) + 1;
    if (days <= MAX_RANGE_DAYS) return days;
  }
  const yesterday = addDays(today, -1);
  if (from === yesterday && to === yesterday) return 'yesterday';
  if (unit === 'month' && from === addMonths(today, -1) && to === endOfMonth(from)) return 'last-month';
  return customPeriod(from, to);
}
/**
 * The period just before (-1) or after (1) this one, the same length: whole months and years
 * step by the calendar. Null when the next period would start after today.
 */
export function shiftPeriod(period: Period, direction: -1 | 1, today: string): Period | null {
  const { from, to } = periodDates(period, today);
  const unit =
    from.endsWith('-01-01') && (period === 'this-year' || to === `${from.slice(0, 4)}-12-31`) ? 'year'
    : from.endsWith('-01') && (period === 'this-month' || to === endOfMonth(from)) ? 'month'
    : 'day';
  let next: { from: string; to: string };
  if (unit === 'day') {
    const span = daysBetween(from, to) + 1;
    next = { from: addDays(from, direction * span), to: addDays(to, direction * span) };
    // A step past today stops at today rather than overlapping the range it came from.
    if (next.to > today) next = { from: next.from, to: today };
  } else {
    const nextFrom = addMonths(from, direction * (unit === 'year' ? 12 : 1));
    const nextTo = unit === 'year' ? `${nextFrom.slice(0, 4)}-12-31` : endOfMonth(nextFrom);
    next = { from: nextFrom, to: nextTo < today ? nextTo : today };
  }
  if (next.from > today || next.from < EARLIEST_DATE || (direction === 1 && to >= today)) return null;
  return settle(next.from, next.to, today, unit);
}

export function appHref(siteId?: string | null, view?: SiteView | null, range: DateRange = DEFAULT_RANGE): string {
  let path = '/app';
  if (siteId) {
    path += `/${encodeURIComponent(siteId)}`;
    if (view && view !== 'overview') path += `/${view}`;
  }
  const query = new URLSearchParams();
  if (isCustomPeriod(range.period)) {
    const { from, to } = customDates(range.period);
    query.set('from', from);
    query.set('to', to);
  } else if (range.period !== DEFAULT_RANGE.period) query.set('days', String(range.period));
  if (range.compare !== DEFAULT_RANGE.compare) query.set('compare', range.compare);
  return query.size ? `${path}?${query}` : path;
}

/** The view for a path segment; a missing segment is the overview, an unknown one is null. */
export function parseView(segment: string | undefined): SiteView | null {
  if (!segment) return 'overview';
  return (siteViews as readonly string[]).includes(segment) ? (segment as SiteView) : null;
}

export function parseRange(params: Pick<URLSearchParams, 'get'>): DateRange {
  const period = parsePeriod(params) ?? DEFAULT_RANGE.period;
  const compare = compareOptions(period).find((option) => option.value === params.get('compare'))?.value ?? 'previous';
  return { period, compare };
}

/** The period a link names: custom ?from=&to= dates, else ?days= (a shortcut or a day count). */
function parsePeriod(params: Pick<URLSearchParams, 'get'>): Period | null {
  const from = params.get('from');
  const to = params.get('to');
  if (isDate(from) && isDate(to)) {
    const period = customPeriod(from, to);
    const dates = customDates(period);
    return dates.from >= EARLIEST_DATE && daysBetween(dates.from, dates.to) < MAX_RANGE_DAYS ? period : null;
  }
  if (from !== null || to !== null) return null;
  const days = params.get('days');
  if (!days) return null;
  if ((namedPeriods as readonly string[]).includes(days)) return days as NamedPeriod;
  if (!/^\d{1,3}$/.test(days)) return null;
  const count = Number(days);
  if (count === 1) return 'today';
  return count >= 2 && count <= MAX_RANGE_DAYS ? count : null;
}
