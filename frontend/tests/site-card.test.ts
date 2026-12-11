import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SiteCard from '../src/lib/components/rollup/SiteCard.svelte';

const site = {
  id: 's1',
  name: 'Shop',
  domain: 'shop.example.com',
  writeKey: 'k',
  serverWriteKey: 'k2',
  antiAdblockServer: 'caddy' as const,
  antiAdblockJsPath: '/a.js',
  antiAdblockBeaconPath: '/b'
};
const zeroTraffic = { visitors: 0, previousVisitors: 0, sessions: 0, pageViews: 0, bounceRate: 0, avgDuration: 0, change: 0, currentOnline: 0, trend: [{ date: '2026-09-30', visitors: 0, pageViews: 0 }] };

describe('site card', () => {
  afterEach(cleanup);

  it('shows a loaded zero-traffic site as quiet, linking to installation settings', () => {
    render(SiteCard, { site: { ...site, overview: zeroTraffic }, range: { period: 28, compare: 'previous' } });
    expect(document.body).toHaveTextContent('No visits in the last 28 days');
    expect(screen.getByRole('link')).toHaveAttribute('href', '/app/s1/settings');
  });

  it('does not mistake a failed overview for a quiet site', () => {
    render(SiteCard, { site, range: { period: 28, compare: 'previous' } });
    expect(document.body).toHaveTextContent('Stats unavailable');
    expect(document.body).not.toHaveTextContent('No visits');
    expect(document.body).not.toHaveTextContent('Check installation');
    expect(screen.getByRole('link')).toHaveAttribute('href', '/app/s1');
  });

  it('shows a placeholder, not "unavailable", while stats are still loading', () => {
    render(SiteCard, { site, range: { period: 28, compare: 'previous' }, pending: true });
    expect(document.body).not.toHaveTextContent('Stats unavailable');
    expect(document.body).not.toHaveTextContent('No visits');
    expect(screen.getByRole('link')).toHaveAttribute('aria-busy', 'true');
  });

  it('draws a single day hour by hour, stopping at the current hour', () => {
    const hourly = Array.from({ length: 24 }, (_, hour) =>
      hour < 12 ? { hour, visitors: hour === 9 ? 6 : 1, pageViews: 2 } : { hour, visitors: null, pageViews: null }
    );
    const overview = { ...zeroTraffic, visitors: 17, pageViews: 24, trend: [{ date: '2026-09-30', visitors: 17, pageViews: 24 }], hourly };
    render(SiteCard, { site: { ...site, overview }, range: { period: 'today', compare: 'previous' } });
    const chart = screen.getByRole('img');
    const nineAm = new Date(2000, 0, 1, 9).toLocaleTimeString(undefined, { hour: 'numeric' });
    expect(chart.getAttribute('aria-label')).toBe(`Shop: 17 visitors today, peaking at 6 at ${nineAm}`);
    // Twelve of 24 hours have happened, so the line ends at 11 AM: 11/23 of the width.
    const line = chart.querySelector('path.line')!.getAttribute('d')!;
    const lastX = Number(line.trim().split(/[ ,]/).at(-2));
    expect(lastX).toBeCloseTo((11 / 23) * 300, 1);
    // The daily trend's single point would have been a flat line across the whole card.
    expect(line).toContain('C');
  });

  it('draws the first hour of the day as a visible line', () => {
    const hourly = Array.from({ length: 24 }, (_, hour) => (hour === 0 ? { hour, visitors: 2, pageViews: 3 } : { hour, visitors: null, pageViews: null }));
    const overview = { ...zeroTraffic, visitors: 2, pageViews: 3, trend: [{ date: '2026-09-30', visitors: 2, pageViews: 3 }], hourly };
    render(SiteCard, { site: { ...site, overview }, range: { period: 'today', compare: 'previous' } });
    const line = screen.getByRole('img').querySelector('path.line')!.getAttribute('d')!;
    expect(Number(line.trim().split(/[ ,L]+/).at(-2))).toBeCloseTo(300 / 23, 1);
  });

  it('keeps the visitor total when no drawn hour has visitors yet', () => {
    const hourly = Array.from({ length: 24 }, (_, hour) => (hour < 10 ? { hour, visitors: 0, pageViews: 0 } : { hour, visitors: null, pageViews: null }));
    const overview = { ...zeroTraffic, visitors: 1, pageViews: 1, trend: [{ date: '2026-09-30', visitors: 1, pageViews: 1 }], hourly };
    render(SiteCard, { site: { ...site, overview }, range: { period: 'today', compare: 'previous' } });
    expect(screen.getByRole('img').getAttribute('aria-label')).toBe('Shop: 1 visitors today');
  });

  it('keeps the daily line for longer ranges', () => {
    const trend = [
      { date: '2026-09-29', visitors: 3, pageViews: 4 },
      { date: '2026-09-30', visitors: 5, pageViews: 6 }
    ];
    render(SiteCard, { site: { ...site, overview: { ...zeroTraffic, visitors: 8, trend } }, range: { period: 7, compare: 'previous' } });
    // The calendar day itself, in any locale or timezone (not the day before, west of UTC).
    const sep30 = new Date(2026, 8, 30).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    expect(screen.getByRole('img').getAttribute('aria-label')).toBe(`Shop: 8 visitors in the last 7 days, peaking at 5 on ${sep30}`);
  });
});
