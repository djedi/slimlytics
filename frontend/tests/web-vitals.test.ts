import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import WebVitals from '../src/lib/components/insights/WebVitals.svelte';
import { ApiClient, type WebVitalSummary, type WebVitalsReport } from '../src/lib/api';
import { formatVital } from '../src/lib/web-vitals';

const metric = (name: WebVitalSummary['metric'], samples: number, p75: number | null, rating: WebVitalSummary['rating'] = null): WebVitalSummary => ({
  metric: name,
  samples,
  p75,
  rating,
  sufficient: p75 !== null
});
const thin = () => [metric('LCP', 3, null), metric('INP', 0, null), metric('CLS', 3, null)];

function report(overrides: Partial<WebVitalsReport> = {}): WebVitalsReport {
  return {
    from: '2026-12-15',
    to: '2026-12-21',
    device: null,
    path: null,
    minSamples: 20,
    pageViews: 200,
    coverage: 0.25,
    metrics: [metric('LCP', 50, 2480, 'good'), metric('INP', 22, 260, 'needs-improvement'), metric('CLS', 50, 0.31, 'poor')],
    devices: [
      { device: 'desktop', pageViews: 150, coverage: 0.3, metrics: [metric('LCP', 45, 2100, 'good'), metric('INP', 20, 180, 'good'), metric('CLS', 45, 0.05, 'good')] },
      { device: 'mobile', pageViews: 50, coverage: 0.1, metrics: thin() }
    ],
    pages: [
      { path: '/pricing', pageViews: 120, coverage: 0.33, metrics: [metric('LCP', 40, 4200, 'poor'), metric('INP', 0, null), metric('CLS', 40, 0.02, 'good')] }
    ],
    trend: [
      { date: '2026-12-20', metrics: thin() },
      { date: '2026-12-21', metrics: [metric('LCP', 30, 2300, 'good'), metric('INP', 2, null), metric('CLS', 30, 0.1, 'good')] }
    ],
    ...overrides
  };
}

afterEach(cleanup);

describe('formatVital', () => {
  it('uses seconds for LCP, milliseconds for INP and a unitless CLS', () => {
    expect(formatVital('LCP', 2480)).toBe('2.48 s');
    expect(formatVital('INP', 184)).toBe('184 ms');
    expect(formatVital('CLS', 0.1235)).toBe('0.12');
    expect(formatVital('LCP', null)).toBe('—');
  });
});

describe('WebVitals', () => {
  it('shows p75, rating, samples and coverage for each metric', () => {
    render(WebVitals, { report: report(), onFilter: vi.fn() });
    const summary = screen.getByRole('list', { name: 'Core Web Vitals at the 75th percentile' });
    const lcp = within(summary).getByText('Largest Contentful Paint').closest('li')!;
    expect(lcp.textContent).toContain('2.48 s');
    expect(lcp.textContent).toContain('Good');
    expect(lcp.textContent).toContain('50 samples');
    expect(within(summary).getByText('Interaction to Next Paint').closest('li')!.textContent).toContain('Needs improvement');
    expect(within(summary).getByText('Cumulative Layout Shift').closest('li')!.textContent).toContain('Poor');
    expect(screen.getByText(/25% of 200 page views/)).toBeTruthy();
  });

  it('explains insufficient samples instead of showing a misleading p75', () => {
    render(WebVitals, { report: report({ metrics: thin() }), onFilter: vi.fn() });
    const summary = screen.getByRole('list', { name: 'Core Web Vitals at the 75th percentile' });
    const lcp = within(summary).getByText('Largest Contentful Paint').closest('li')!;
    expect(lcp.textContent).toContain('Not enough samples');
    expect(lcp.textContent).toContain('3 of 20');
    const devices = screen.getByRole('table', { name: 'Core Web Vitals by device' });
    const mobile = within(devices).getByText('Mobile').closest('tr')!;
    expect(mobile.textContent).toContain('—');
  });

  it('lists pages and daily trend rows, skipping days without samples', () => {
    render(WebVitals, { report: report(), onFilter: vi.fn() });
    const pages = screen.getByRole('table', { name: 'Core Web Vitals by page' });
    expect(within(pages).getByText('/pricing').closest('tr')!.textContent).toContain('4.20 s');
    const trend = screen.getByRole('table', { name: 'Daily Core Web Vitals trend' });
    expect(within(trend).getAllByRole('row')).toHaveLength(3);
    expect(within(trend).getByText('2026-12-21').closest('tr')!.textContent).toContain('2.30 s');
  });

  it('filters by device and page, and clears the filter', async () => {
    const onFilter = vi.fn();
    const view = render(WebVitals, { report: report(), onFilter });
    await fireEvent.change(screen.getByLabelText('Device'), { target: { value: 'mobile' } });
    expect(onFilter).toHaveBeenLastCalledWith({ device: 'mobile', path: null });
    await fireEvent.click(screen.getByRole('button', { name: 'Show trend for /pricing' }));
    expect(onFilter).toHaveBeenLastCalledWith({ device: null, path: '/pricing' });

    await view.rerender({ report: report({ path: '/pricing', device: 'mobile' }), onFilter });
    expect(screen.getByText(/Filtered to/).textContent).toContain('/pricing');
    await fireEvent.click(screen.getByRole('button', { name: 'Clear filter' }));
    expect(onFilter).toHaveBeenLastCalledWith({ device: null, path: null });
  });

  it('shows setup guidance when nothing has been collected', () => {
    const none = [metric('LCP', 0, null), metric('INP', 0, null), metric('CLS', 0, null)];
    render(WebVitals, { report: report({ metrics: none, devices: [], pages: [], trend: [], coverage: null }), onFilter: vi.fn() });
    expect(screen.getByText(/data-web-vitals="true"/)).toBeTruthy();
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('offers a retry when loading fails', async () => {
    const onRetry = vi.fn();
    render(WebVitals, { report: null, loadFailed: true, onRetry, onFilter: vi.fn() });
    expect(screen.getByRole('alert').textContent).toContain('Core Web Vitals could not be loaded');
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onRetry).toHaveBeenCalled();
  });
});

describe('ApiClient.webVitals', () => {
  it('requests the report with encoded device and page filters', async () => {
    const fetcher = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => new Response(JSON.stringify(report()), { status: 200, headers: { 'content-type': 'application/json' } }));
    const api = new ApiClient('/api', fetcher, false);
    await api.webVitals('s1', 7, { device: 'mobile', path: '/a b?x' });
    const url = String(fetcher.mock.calls[0][0]);
    expect(url).toMatch(/^\/api\/sites\/s1\/web-vitals\?from=\d{4}-\d{2}-\d{2}&to=\d{4}-\d{2}-\d{2}&device=mobile&path=%2Fa%20b%3Fx$/);
    await api.webVitals('s1', 7);
    expect(String(fetcher.mock.calls[1][0])).not.toMatch(/device=|path=/);
  });
});
