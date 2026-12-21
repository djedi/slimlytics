import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  attentionHref,
  attentionState,
  evidenceText,
  parseFocus,
  scopeAttention,
  type AttentionFinding,
  type AttentionReport
} from '../src/lib/attention';
import AttentionPanel from '../src/lib/components/rollup/AttentionPanel.svelte';

const id = () => crypto.randomUUID();
const shop = id();
const blog = id();

const finding = (overrides: Partial<AttentionFinding> = {}): AttentionFinding => ({
  siteId: shop,
  siteName: 'Shop',
  kind: 'organicDecline',
  severity: 'high',
  score: 310,
  opportunity: 35,
  title: 'Organic visitors to /guide fell -88%',
  evidence: { path: '/guide', current: 5, previous: 40, change: -87.5 },
  recommendation: 'Refresh the page.',
  link: { view: 'pages', days: 7, filter: { dimension: 'page', value: '/guide' } },
  ...overrides
});
const report = (overrides: Partial<AttentionReport> = {}): AttentionReport => ({
  days: 7,
  sort: 'priority',
  sitesChecked: 2,
  findings: [],
  partial: [],
  ...overrides
});

afterEach(cleanup);

describe('attention helpers', () => {
  it('builds a deep link with the period and focus', () => {
    const dated = { ...finding().link, from: '2026-03-04', to: '2026-03-10' };
    expect(attentionHref(finding({ link: dated }))).toBe(`/app/${shop}/pages?from=2026-03-04&to=2026-03-10&traffic=human&focus=page%3A%2Fguide`);
    const overview = attentionHref(finding({ link: { ...dated, view: 'overview', filter: null } }));
    expect(new URL(overview, 'https://example.test').searchParams.get('traffic')).toBe('human');
    expect(attentionHref(finding({ link: { view: 'settings', days: 28, filter: null } }))).toBe(`/app/${shop}/settings`);
    expect(parseFocus(new URLSearchParams('focus=page%3A%2Fguide'))).toEqual({ dimension: 'page', value: '/guide' });
    expect(parseFocus(new URLSearchParams('focus=broken'))).toBeNull();
    expect(parseFocus(new URLSearchParams(''))).toBeNull();
  });

  it('tells quiet from partial and scopes to the shown sites', () => {
    expect(attentionState(report())).toBe('quiet');
    const partial = report({ partial: [{ siteId: blog, siteName: 'Blog', reason: 'shortHistory' }] });
    expect(attentionState(partial)).toBe('partial');
    expect(attentionState(report({ findings: [finding()] }))).toBe('findings');
    const scoped = scopeAttention(report({ findings: [finding()], partial: partial.partial }), [blog]);
    expect(scoped.findings).toEqual([]);
    expect(scoped.partial).toHaveLength(1);
    expect(scoped.sitesChecked).toBe(1);
    expect(scopeAttention(partial, null)).toBe(partial);
  });

  it('describes evidence per kind', () => {
    expect(evidenceText(finding())).toBe('40 → 5 visitors vs previous 7 days');
    expect(
      evidenceText(
        finding({
          kind: 'deviceConversionDrop',
          evidence: { rate: 0, previousRate: 20, sessions: 60, previousSessions: 200 }
        })
      )
    ).toBe('20% → 0% of 60 sessions (was 200)');
    expect(evidenceText(finding({ kind: 'newReferral', evidence: { current: 15 } }))).toBe(
      '15 visitors, none in the previous 7 days'
    );
  });
});

describe('AttentionPanel', () => {
  it('refreshes outages and recovery without overlapping requests or polling after unmount', async () => {
    vi.useFakeTimers();
    try {
      let finish!: (value: AttentionReport) => void;
      const load = vi.fn().mockResolvedValueOnce(report())
        .mockImplementationOnce(() => new Promise<AttentionReport>((resolve) => { finish = resolve; }))
        .mockResolvedValue(report());
      const panel = render(AttentionPanel, { load });
      await vi.advanceTimersByTimeAsync(0);
      expect(screen.getByText(/All quiet/)).toBeTruthy();
      await vi.advanceTimersByTimeAsync(600_000);
      expect(load).toHaveBeenCalledTimes(2);
      finish(report({ findings: [finding({ kind: 'trackingOutage', title: 'Tracking appears to be down',
        evidence: { summary: 'Silent for six hours' }, link: { view: 'settings', days: 7, filter: null } })] }));
      await vi.advanceTimersByTimeAsync(0);
      expect(screen.getByText('Silent for six hours')).toBeTruthy();
      await vi.advanceTimersByTimeAsync(300_000);
      expect(screen.getByText(/All quiet/)).toBeTruthy();
      panel.unmount();
      await vi.advanceTimersByTimeAsync(300_000);
      expect(load).toHaveBeenCalledTimes(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it('reloads on membership change and rejects stale findings', async () => {
    const load = vi.fn(async () => report({ findings: [finding()] }));
    const panel = render(AttentionPanel, { load, siteIds: [shop, blog], membershipKey: `${shop},${blog}` });
    expect(await screen.findByText(/Organic visitors/)).toBeTruthy();
    await panel.rerender({ load, siteIds: [blog], membershipKey: blog });
    expect(await screen.findByText(/All quiet/)).toBeTruthy();
    expect(screen.queryByText(/Organic visitors/)).toBeNull();
    expect(load).toHaveBeenCalledTimes(2);
  });
  it('shows ranked findings with evidence, recommendation and link, and re-sorts', async () => {
    const load = vi.fn(async () =>
      report({ findings: [finding(), finding({ siteId: blog, siteName: 'Blog', kind: 'newReferral', severity: 'low', title: 'New referral from news.example', evidence: { current: 15 }, recommendation: 'Thank the author.', link: { view: 'referrers', days: 7, filter: { dimension: 'referrer', value: 'news.example' } } })] })
    );
    render(AttentionPanel, { load });
    expect(await screen.findByText('Organic visitors to /guide fell -88%')).toBeTruthy();
    expect(screen.getByText('Refresh the page.')).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Open pages for /guide' }).getAttribute('href')).toContain('focus=');
    expect(load).toHaveBeenLastCalledWith(7, 'priority');
    await fireEvent.change(screen.getByLabelText('Sort attention items'), { target: { value: 'opportunity' } });
    await waitFor(() => expect(load).toHaveBeenLastCalledWith(7, 'opportunity'));
  });

  it('limits findings to the current portfolio view', async () => {
    render(AttentionPanel, { load: async () => report({ findings: [finding()] }), siteIds: [blog] });
    expect(await screen.findByText(/All quiet/)).toBeTruthy();
    expect(screen.queryByText(/Organic visitors/)).toBeNull();
  });

  it('shows partial data separately', async () => {
    render(AttentionPanel, {
      load: async () => report({ partial: [{ siteId: blog, siteName: 'Blog', reason: 'unavailable' }] })
    });
    expect(await screen.findByText(/Nothing unusual among the sites that could be checked/)).toBeTruthy();
    expect(screen.getByText('Blog: data could not be read')).toBeTruthy();
  });

  it('treats a malformed response as a failure', async () => {
    render(AttentionPanel, { load: async () => ({}) as AttentionReport });
    expect(await screen.findByRole('alert')).toBeTruthy();
  });

  it('recovers from a failed load with retry', async () => {
    const load = vi.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValue(report());
    render(AttentionPanel, { load });
    expect(await screen.findByRole('alert')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText(/All quiet/)).toBeTruthy();
  });
});
