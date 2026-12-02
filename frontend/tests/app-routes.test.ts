import { describe, expect, it } from 'vitest';
import {
  DEFAULT_RANGE,
  appHref,
  compareOptions,
  compareText,
  customPeriod,
  isSingleDay,
  parseRange,
  parseView,
  periodDates,
  periodLabel,
  periodText,
  rangeKey,
  shiftPeriod
} from '../src/lib/app-routes';

describe('dashboard routes', () => {
  it('builds workspace, site, and view paths', () => {
    expect(appHref()).toBe('/app');
    expect(appHref('site-1')).toBe('/app/site-1');
    expect(appHref('site-1', 'overview')).toBe('/app/site-1');
    expect(appHref('site-1', 'spy')).toBe('/app/site-1/spy');
    expect(appHref('a b', 'operating-systems')).toBe('/app/a%20b/operating-systems');
  });

  it('keeps a non-default date range in the query string', () => {
    expect(appHref('site-1', 'pages', { period: 7, compare: 'previous' })).toBe('/app/site-1/pages?days=7');
    expect(appHref('site-1', 'pages', DEFAULT_RANGE)).toBe('/app/site-1/pages');
    expect(appHref(undefined, undefined, { period: 90, compare: 'previous' })).toBe('/app?days=90');
    expect(appHref('site-1', null, { period: 'today', compare: 'week' })).toBe('/app/site-1?days=today&compare=week');
  });

  it('parses views, treating a missing view as overview', () => {
    expect(parseView(undefined)).toBe('overview');
    expect(parseView('referrers')).toBe('referrers');
    expect(parseView('search')).toBe('search');
    expect(parseView('rollup')).toBeNull();
    expect(parseView('nope')).toBeNull();
  });

  it('accepts only the offered date ranges', () => {
    const parse = (query: string) => parseRange(new URLSearchParams(query));
    expect(parse('')).toEqual(DEFAULT_RANGE);
    expect(parse('days=7')).toEqual({ period: 7, compare: 'previous' });
    expect(parse('days=today')).toEqual({ period: 'today', compare: 'previous' });
    expect(parse('days=yesterday&compare=week')).toEqual({ period: 'yesterday', compare: 'week' });
    expect(parse('days=13')).toEqual({ period: 13, compare: 'previous' });
    expect(parse('days=1')).toEqual({ period: 'today', compare: 'previous' });
    expect(parse('days=368')).toEqual(DEFAULT_RANGE);
    expect(parse('days=0')).toEqual(DEFAULT_RANGE);
    expect(parse('days=3.5')).toEqual(DEFAULT_RANGE);
    expect(parse('days=this-month')).toEqual({ period: 'this-month', compare: 'previous' });
    expect(parse('days=last-month')).toEqual({ period: 'last-month', compare: 'previous' });
    expect(parse('days=abc&compare=nope')).toEqual(DEFAULT_RANGE);
    // A week-earlier comparison is offered only for a single day.
    expect(parse('days=28&compare=week')).toEqual(DEFAULT_RANGE);
  });

  it('keeps a custom range as from and to dates', () => {
    const range = { period: customPeriod('2026-11-03', '2026-11-09'), compare: 'previous' as const };
    expect(appHref('site-1', 'pages', range)).toBe('/app/site-1/pages?from=2026-11-03&to=2026-11-09');
    const parse = (query: string) => parseRange(new URLSearchParams(query));
    expect(parse('from=2026-11-03&to=2026-11-09')).toEqual(range);
    // Reversed dates are put in order; a single day offers the week comparison.
    expect(parse('from=2026-11-09&to=2026-11-03').period).toBe('2026-11-03..2026-11-09');
    expect(parse('from=2026-11-03&to=2026-11-03&compare=week')).toEqual({ period: '2026-11-03..2026-11-03', compare: 'week' });
    // Custom dates win over days=.
    expect(parse('days=7&from=2026-11-03&to=2026-11-09')).toEqual(range);
  });

  it('rejects malformed or oversized custom ranges', () => {
    const parse = (query: string) => parseRange(new URLSearchParams(query));
    expect(parse('from=2026-02-31&to=2026-03-02')).toEqual(DEFAULT_RANGE);
    expect(parse('from=2026-1-3&to=2026-01-09')).toEqual(DEFAULT_RANGE);
    expect(parse('from=2026-11-03')).toEqual(DEFAULT_RANGE);
    expect(parse('from=0099-05-01&to=0099-05-03')).toEqual(DEFAULT_RANGE);
    expect(parse('from=1969-12-31&to=1970-01-02')).toEqual(DEFAULT_RANGE);
    expect(parse('from=2025-01-01&to=2026-01-03')).toEqual(DEFAULT_RANGE);
    expect(parse('from=2025-01-01&to=2026-01-02').period).toBe('2025-01-01..2026-01-02');
  });

  it('resolves every kind of period to inclusive dates', () => {
    const today = '2026-12-01';
    expect(periodDates('today', today)).toEqual({ from: today, to: today });
    expect(periodDates('yesterday', today)).toEqual({ from: '2026-11-30', to: '2026-11-30' });
    expect(periodDates(3, today)).toEqual({ from: '2026-11-29', to: today });
    expect(periodDates('this-month', today)).toEqual({ from: '2026-12-01', to: today });
    expect(periodDates('last-month', today)).toEqual({ from: '2026-11-01', to: '2026-11-30' });
    expect(periodDates('last-month', '2026-03-31')).toEqual({ from: '2026-02-01', to: '2026-02-28' });
    expect(periodDates('this-year', today)).toEqual({ from: '2026-01-01', to: today });
    expect(periodDates('last-month', '2026-01-15')).toEqual({ from: '2025-12-01', to: '2025-12-31' });
    expect(periodDates(customPeriod('2026-10-01', '2026-10-05'), today)).toEqual({ from: '2026-10-01', to: '2026-10-05' });
  });

  it('describes periods in words', () => {
    expect(periodLabel(3)).toBe('Last 3 days');
    expect(periodLabel(13)).toBe('Last 13 days');
    expect(periodLabel('this-month')).toBe('This month');
    expect(periodLabel(customPeriod('2026-11-03', '2026-11-09'))).toMatch(/Nov 3.+9, 2026/);
    expect(periodLabel(customPeriod('2026-11-03', '2026-11-03'))).toBe('Nov 3, 2026');
    expect(periodText(3)).toBe('in the last 3 days');
    expect(periodText('last-month')).toBe('last month');
    expect(periodText(customPeriod('2026-11-03', '2026-11-03'))).toBe('on Nov 3, 2026');
    expect(periodText(customPeriod('2026-11-03', '2026-11-09'))).toMatch(/^from Nov 3.+9, 2026$/);
  });

  it('treats a custom single day like yesterday for comparisons', () => {
    const day = customPeriod('2026-11-03', '2026-11-03');
    expect(isSingleDay(day)).toBe(true);
    expect(isSingleDay(customPeriod('2026-11-03', '2026-11-04'))).toBe(false);
    expect(compareOptions(day).map((option) => option.value)).toEqual(['previous', 'week']);
    expect(compareText({ period: day, compare: 'previous' })).toBe('vs. the day before');
    expect(compareText({ period: day, compare: 'week' })).toBe('vs. same day last week');
    // Today picked on the calendar is still in progress, like the Today shortcut.
    expect(compareText({ period: day, compare: 'previous' }, '2026-11-03')).toBe('vs. the day before at this time');
    expect(compareText({ period: day, compare: 'previous' }, '2026-11-04')).toBe('vs. the day before');
    expect(rangeKey({ period: day, compare: 'week' })).toBe('2026-11-03..2026-11-03:week');
  });

  it('steps a period back and forward by its own length', () => {
    const today = '2026-12-01';
    expect(shiftPeriod(7, -1, today)).toBe('2026-11-18..2026-11-24');
    expect(shiftPeriod('2026-11-18..2026-11-24', 1, today)).toBe(7);
    expect(shiftPeriod('today', -1, today)).toBe('yesterday');
    expect(shiftPeriod('yesterday', 1, today)).toBe('today');
    expect(shiftPeriod('yesterday', -1, today)).toBe('2026-11-29..2026-11-29');
    // Months and years step by the calendar.
    expect(shiftPeriod('last-month', -1, today)).toBe('2026-10-01..2026-10-31');
    expect(shiftPeriod('this-month', -1, today)).toBe('last-month');
    expect(shiftPeriod('2026-10-01..2026-10-31', 1, today)).toBe('last-month');
    expect(shiftPeriod('last-month', 1, today)).toBe('this-month');
    expect(shiftPeriod('this-year', -1, today)).toBe('2025-01-01..2025-12-31');
    // A step that would pass today stops there instead of overlapping the range it left.
    expect(shiftPeriod('2026-11-20..2026-11-26', 1, today)).toBe(5);
    // Nor before the earliest date links accept.
    expect(shiftPeriod('1970-01-01..1970-01-01', -1, today)).toBeNull();
    // Nothing lies after today.
    expect(shiftPeriod('today', 1, today)).toBeNull();
    expect(shiftPeriod(28, 1, today)).toBeNull();
    expect(shiftPeriod('this-month', 1, today)).toBeNull();
  });
});
