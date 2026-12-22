import { RevenueSettings } from '../src/lib/revenue-settings.ts';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import RevenueAttribution from '../src/lib/components/insights/RevenueAttribution.svelte';
import type { RevenueAttributionReport, RevenueChannel, RevenueChannelRow } from '../src/lib/api.ts';

const row = (channel: RevenueChannel, overrides: Partial<RevenueChannelRow> = {}): RevenueChannelRow => ({
  channel,
  visitors: channel === 'unknown' ? null : 0,
  customers: 0,
  conversions: 0,
  grossRevenue: 0,
  refunds: 0,
  netRevenue: 0,
  revenuePerVisitor: null,
  ...overrides
});

function report(overrides: Partial<RevenueAttributionReport> = {}): RevenueAttributionReport {
  return {
    from: '2026-12-01',
    to: '2026-12-21',
    enabled: true,
    canEdit: false,
    visitors: 3,
    currencies: ['EUR', 'USD'],
    byCurrency: [
      {
        currency: 'EUR',
        channels: [row('ai'), row('search'), row('direct'), row('other'),
          row('unknown', { conversions: 1, customers: 1, grossRevenue: 15, netRevenue: 15 })],
        total: { visitors: 3, customers: 1, conversions: 1, grossRevenue: 15, refunds: 0, netRevenue: 15, revenuePerVisitor: 5 },
        events: [{ eventName: 'purchase', goal: null, conversions: 1, netRevenue: 15 }]
      },
      {
        currency: 'USD',
        channels: [
          row('ai', { visitors: 1, customers: 1, conversions: 1, grossRevenue: 100, refunds: 30, netRevenue: 70, revenuePerVisitor: 70 }),
          row('search'),
          row('direct', { visitors: 2, revenuePerVisitor: 0 }),
          row('other'),
          row('unknown', { conversions: 1, customers: 1, grossRevenue: 20, netRevenue: 20 })
        ],
        total: { visitors: 3, customers: 1, conversions: 2, grossRevenue: 120, refunds: 30, netRevenue: 90, revenuePerVisitor: 30 },
        events: [{ eventName: 'purchase', goal: 'Purchase', conversions: 2, netRevenue: 90 }]
      }
    ],
    limits: ['Currencies are never converted or summed together.'],
    ...overrides
  };
}

afterEach(cleanup);

describe('RevenueAttribution', () => {
  it('offers retry on load failure and flags retained results as stale', async () => {
    const onRetry = vi.fn();
    const props = { canEdit: false, onToggle: vi.fn(), loadFailed: true, onRetry };
    const view = render(RevenueAttribution, { ...props, report: null });
    expect(screen.getByRole('alert').textContent).toContain('Revenue by channel');
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onRetry).toHaveBeenCalledOnce();
    await view.rerender({ ...props, report: report() });
    expect(screen.getByRole('alert').textContent).toContain('last successful');
    expect(screen.getByRole('table', { name: /USD/ })).toBeTruthy();
  });
  it('keeps a successful toggle across overlapping reads but accepts later changes', () => {
    const settings = new RevenueSettings();
    const pending = settings.beginRead('site-a');
    const other = settings.beginRead('site-b');
    settings.saved('site-a', false);
    expect(pending(report())).toEqual(report({ enabled: false }));
    expect(other(report()).enabled).toBe(true);
    expect(settings.beginRead('site-a')(report()).enabled).toBe(true);
  });
  it('reports each currency separately with refunds and unknown attribution', () => {
    render(RevenueAttribution, { report: report(), canEdit: false, onToggle: vi.fn() });
    const usd = screen.getByRole('table', { name: /USD/ });
    expect(usd.textContent).toContain('USD');
    const ai = within(usd).getByRole('row', { name: /AI assistants/ });
    expect(ai.textContent).toContain('$100.00');
    expect(ai.textContent).toContain('−$30.00');
    expect(ai.textContent).toContain('$70.00');
    const unknown = within(usd).getByRole('row', { name: /Unknown/ });
    expect(unknown.textContent).toContain('$20.00');
    expect(within(unknown).getAllByText('—').length).toBeGreaterThan(0);
    const eur = screen.getByRole('table', { name: /EUR/ });
    expect(within(eur).getByRole('row', { name: /Unknown/ }).textContent).toContain('€15.00');
    expect(screen.getByText(/never converted/)).toBeTruthy();
    expect(screen.getByText('Purchase')).toBeTruthy();
    // Viewers cannot change the opt-in.
    expect(screen.queryByRole('button', { name: /attribution/i })).toBeNull();
  });

  it('explains the opt-in and lets editors enable it', async () => {
    const onToggle = vi.fn().mockResolvedValue(undefined);
    render(RevenueAttribution, {
      report: report({ enabled: false, currencies: [], byCurrency: [] }),
      canEdit: true,
      onToggle
    });
    expect(screen.getByText(/off for this site/i)).toBeTruthy();
    expect(screen.getByText(/No server-reported conversions/i)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: /Enable attribution/i }));
    expect(onToggle).toHaveBeenCalledWith(true);
  });
});
