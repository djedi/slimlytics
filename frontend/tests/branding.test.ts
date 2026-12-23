import { existsSync, readFileSync } from 'node:fs';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient, type Overview } from '../src/lib/api';
import { BRAND_TEMPLATES, allowedMetrics, brandsForSite, logoProblem, safeAccent, safeLogo, type PortfolioBrand } from '../src/lib/branding';
import { buildMilestoneReport, renderMilestoneSvg, renderPrintableHtml } from '../src/lib/milestone-report';
import { sharedTitle, type SharedView } from '../src/lib/shares';
import MilestoneReport from '../src/lib/components/MilestoneReport.svelte';
import PortfolioBranding from '../src/lib/components/rollup/PortfolioBranding.svelte';
import ShareLinksSettings from '../src/lib/components/ShareLinksSettings.svelte';
import SharedDashboard from '../src/lib/components/SharedDashboard.svelte';
import SharedPage from '../src/lib/components/SharedPage.svelte';

// Synthetic fixtures only.
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;
const LOGO = 'data:image/png;base64,iVBORw0KGgo=';
const brand = (extra: Partial<PortfolioBrand> = {}): PortfolioBrand => ({
  displayName: 'Acme <Agency>', accentColor: '#aa3300', footer: 'Prepared by Acme', attribution: false, template: 'overview', logo: LOGO, ...extra
});
const meta = { displayName: 'Acme <Agency>', template: 'overview' as const };
const groups = [
  { id: 'g-a', name: 'Client A', siteIds: ['a'], brand: meta },
  { id: 'g-b', name: 'Client B', siteIds: ['b'], brand: { displayName: 'Other client', template: 'full' as const } },
  { id: 'g-c', name: 'Unbranded', siteIds: ['a'], brand: null }
];
const site = { id: 'a', name: 'Shop', domain: 'shop.example.test' };
const overview = { visitors: 4200, sessions: 5000, pageViews: 12345, bounceRate: 0.4, avgDuration: 90, change: 0, currentOnline: 0, trend: [] } as Overview;
const options = { stats: ['visitors', 'sessions', 'bounceRate'] as ('visitors' | 'sessions' | 'bounceRate')[], showSiteName: true, showDomain: true, attribution: true };
const view = (extra: Partial<Extract<SharedView, { locked: false }>> = {}): Extract<SharedView, { locked: false }> => ({
  locked: false, kind: 'client', label: 'Monthly numbers', siteName: 'Shop', attribution: false, metrics: ['visitors'],
  brand: { name: 'Acme <Agency>', accentColor: '#aa3300', footer: 'Prepared by Acme', logo: LOGO },
  range: { from: '2026-12-01', to: '2026-12-02', days: 2 },
  data: { stats: { visitors: { current: 12, previous: 6, changePercent: 100 } }, reports: {} }, ...extra
});
const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { 'content-type': 'application/json' } });

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('branding rules', () => {
  it('offers a site only the branding of portfolios that contain it', () => {
    expect(brandsForSite(groups, 'a').map((b) => b.id)).toEqual(['g-a']);
    expect(brandsForSite(groups, 'b').map((b) => b.id)).toEqual(['g-b']);
    expect(brandsForSite(groups, 'unknown')).toEqual([]);
  });

  // The standalone frontend Docker build has no backend source. Always check the
  // client contract there; additionally compare Rust definitions in a full checkout.
  it('matches the backend template allowlists', () => {
    const overview = ['visitors', 'pageViews', 'sessions', 'trend'];
    expect(allowedMetrics('overview')).toEqual(overview);
    expect(allowedMetrics('acquisition')).toEqual([...overview, 'referrers', 'countries', 'campaigns']);
    expect(allowedMetrics('full')).toEqual(['visitors', 'pageViews', 'sessions', 'bounceRate', 'avgDuration', 'trend', 'pages', 'referrers', 'countries', 'devices', 'campaigns']);
    if (!existsSync('../backend/src/branding.rs')) return;
    const rust = readFileSync('../backend/src/branding.rs', 'utf8');
    for (const template of BRAND_TEMPLATES) {
      const block = rust.split(`key: "${template.key}"`)[1].split('],')[0];
      expect([...block.matchAll(/"(\w+)"/g)].map((m) => m[1])).toEqual(template.metrics);
    }
  });

  it('accepts only inline PNG/JPEG logos and hex colours', () => {
    expect(safeLogo(LOGO)).toBe(LOGO);
    for (const bad of ['https://evil.example.test/x.png', 'data:image/svg+xml;base64,PHN2Zz4=', `${LOGO}" onload="x`, null]) expect(safeLogo(bad)).toBeNull();
    expect(safeAccent('#AA3300')).toBe('#AA3300');
    expect(safeAccent('red;}')).toBeNull();
    expect(logoProblem({ type: 'image/svg+xml', size: 10 })).toMatch(/PNG or JPEG/);
    expect(logoProblem({ type: 'image/png', size: 200_000 })).toMatch(/128 KB/);
    expect(logoProblem({ type: 'image/png', size: 1000 })).toBe('');
    expect(allowedMetrics('overview')).not.toContain('pages');
  });
});

describe('branded PDF', () => {
  it('applies the template, logo and attribution', () => {
    const report = buildMilestoneReport(site, overview, { ...options, brand: { ...brand(), siteIds: ['a'] } });
    expect(report.stats.map((s) => s.key)).toEqual(['visitors', 'sessions']);
    const html = renderPrintableHtml(report);
    expect(html).toContain(`src="${LOGO}"`);
    expect(html).toContain('Acme &lt;Agency&gt;');
    expect(html).toContain('Prepared by Acme');
    expect(html).toContain('#aa3300');
    expect(html).not.toContain('Slimlytics');
    const svg = new DOMParser().parseFromString(renderMilestoneSvg(report), 'image/svg+xml');
    expect(svg.querySelector('parsererror')).toBeNull();
    expect(svg.querySelector('image')?.getAttribute('href')).toBe(LOGO);
  });

  it('refuses another client’s branding and drops unsafe assets', () => {
    expect(() => buildMilestoneReport(site, overview, { ...options, brand: { ...brand(), siteIds: ['b'] } })).toThrow(/does not include this site/i);
    const report = buildMilestoneReport(site, overview, { ...options, brand: { ...brand({ logo: 'https://evil.example.test/x.png', accentColor: '"><script>' }), siteIds: ['a'] } });
    expect(renderPrintableHtml(report)).not.toMatch(/evil|<script/);
  });

  it('blocks stale exports when a refreshed portfolio narrows its template', async () => {
    const brands = brandsForSite(groups, 'a');
    const loadBrand = vi.fn(async () => brand({ template: 'full' }));
    const { rerender } = render(MilestoneReport, { site, overview, brands: [{ ...brands[0], template: 'full' }], loadBrand });
    await fireEvent.click(screen.getByRole('button', { name: /create shareable image/i }));
    await fireEvent.change(screen.getByLabelText('Client branding'), { target: { value: 'g-a' } });
    await waitFor(() => expect(document.querySelector('.milestone-image image')).not.toBeNull());
    await fireEvent.click(screen.getByLabelText('Bounce rate'));
    loadBrand.mockRejectedValueOnce(new Error('offline'));
    await rerender({ site, overview, brands, loadBrand });
    expect(screen.getByRole('button', { name: /print/i })).toBeDisabled();
    expect(screen.getByLabelText('Bounce rate')).toBeDisabled();
  });

  it('loads the chosen branding on request and blocks export if it fails', async () => {
    const loadBrand = vi.fn(async () => brand());
    render(MilestoneReport, { site, overview, brands: brandsForSite(groups, 'a'), loadBrand });
    await fireEvent.click(screen.getByRole('button', { name: /create shareable image/i }));
    expect(loadBrand).not.toHaveBeenCalled();
    expect(screen.queryByText('Other client')).toBeNull();
    await fireEvent.change(screen.getByLabelText('Client branding'), { target: { value: 'g-a' } });
    await waitFor(() => expect(document.querySelector('.milestone-image image')).not.toBeNull());
    expect(screen.getByLabelText('Bounce rate')).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: /print/i }));
    const frame = document.querySelector('iframe')!;
    expect(frame.srcdoc).toContain('Acme &lt;Agency&gt;');
    expect(frame.srcdoc).not.toContain('Slimlytics');
    frame.remove();
    loadBrand.mockRejectedValueOnce(new Error('offline'));
    await fireEvent.change(screen.getByLabelText('Client branding'), { target: { value: '' } });
    await fireEvent.change(screen.getByLabelText('Client branding'), { target: { value: 'g-a' } });
    expect(await screen.findByRole('alert')).toHaveTextContent('offline');
    expect(screen.getByRole('button', { name: /print/i })).toBeDisabled();
  });
});

describe('branded shared dashboard', () => {
  it('shows the client brand instead of Slimlytics', () => {
    render(SharedDashboard, { view: view() });
    expect(screen.getByAltText('Acme <Agency>')).toHaveAttribute('src', LOGO);
    expect(screen.getByText('Prepared by Acme')).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('Slimlytics');
  });

  it('uses a neutral title until a branded or unattributed link is loaded', () => {
    expect(sharedTitle(null)).toBe('Shared dashboard');
    expect(sharedTitle({ locked: true, kind: 'client', attribution: false })).toBe('Shared dashboard');
    expect(sharedTitle(view())).toBe('Monthly numbers · Acme <Agency>');
    expect(sharedTitle(view({ brand: null, attribution: true }))).toBe('Monthly numbers · Slimlytics');
    expect(sharedTitle(view({ brand: null }))).toBe('Monthly numbers');
  });

  it('replaces the product favicon on white-label pages', async () => {
    const icon = document.head.appendChild(Object.assign(document.createElement('link'), { rel: 'icon', href: '/favicon.ico' }));
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(json(view()));
    render(SharedPage, { token: crypto.randomUUID(), base: '/api' });
    await screen.findByText('Monthly numbers');
    await waitFor(() => expect(icon.getAttribute('href')).toBe(LOGO));
    icon.remove();
  });
});

describe('publishing with branding', () => {
  it('limits metrics to the template and sends the portfolio', async () => {
    const bodies: Record<string, unknown>[] = [];
    const fetcher = vi.fn(async (_url: string, init: RequestInit = {}) => {
      if (init.method !== 'POST') return json({ shares: [], limit: 50 });
      bodies.push(JSON.parse(String(init.body)));
      return json({ error: { code: 'bad_request', message: 'stop here' } }, 400);
    });
    render(ShareLinksSettings, {
      siteId: 'a', canManage: true, api: new ApiClient('/api', fetcher as unknown as typeof fetch), origin: 'https://stats.example.test', brands: brandsForSite(groups, 'a')
    });
    await screen.findByText(/No share links yet/);
    await fireEvent.click(screen.getByLabelText('Top pages'));
    await fireEvent.change(screen.getByLabelText('Client branding'), { target: { value: 'g-a' } });
    expect(screen.getByLabelText('Top pages')).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: 'Create link' }));
    await waitFor(() => expect(bodies).toHaveLength(1));
    expect(bodies[0]).toMatchObject({ portfolioId: 'g-a' });
    expect(bodies[0].metrics).not.toContain('pages');
  });
});

describe('PortfolioBranding', () => {
  function setup(existing: PortfolioBrand | null) {
    const calls: { url: string; method: string; body: unknown }[] = [];
    const subscription = { cadence: 'weekly', enabled: false, timezone: 'UTC', sendHour: 8, weekday: 1, aiSummary: false, nextRunAt: null, lastSentAt: null };
    const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? 'GET';
      calls.push({ url, method, body: init.body });
      if (url.endsWith('/logo')) return method === 'PUT' ? json({ error: { message: 'logo must be a PNG or JPEG' } }, 400) : json({ ...existing, logo: null });
      if (url.endsWith('/brand')) return method === 'GET' ? json({ brand: existing }) : json({ ...brand({ logo: null }), ...JSON.parse(String(init.body)) });
      if (url.endsWith('/preview')) return json({ cadence: 'weekly', subject: 'Acme weekly report', text: 'plain', html: '<p>Rich</p>' });
      if (url.endsWith('/reports')) return json({ emailAvailable: true, emailVerified: true, email: 'agency@example.test', subscriptions: [subscription] });
      return json({ ...subscription, ...JSON.parse(String(init.body)) });
    });
    const onchange = vi.fn();
    const ui = render(PortfolioBranding, { group: groups[0], api: new ApiClient('/api', fetcher as unknown as typeof fetch), onchange, onclose: vi.fn() });
    return { calls, onchange, ui };
  }

  it('keeps unsaved edits when the portfolio list refreshes', async () => {
    const { calls, ui } = setup(brand());
    const name = await screen.findByLabelText('Brand name');
    await fireEvent.input(name, { target: { value: 'Unsaved edit' } });
    const before = calls.length;
    await ui.rerender({ group: structuredClone(groups[0]) });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(calls).toHaveLength(before);
    expect(screen.getByLabelText('Brand name')).toHaveValue('Unsaved edit');
  });

  it('saves branding, then offers logo and email settings', async () => {
    const { calls, onchange } = setup(null);
    await fireEvent.input(await screen.findByLabelText('Brand name'), { target: { value: 'New brand' } });
    expect(screen.queryByLabelText(/Logo/)).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: 'Save branding' }));
    expect(await screen.findByLabelText(/Logo/)).toBeInTheDocument();
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.url).toBe('/api/portfolios/g-a/brand');
    expect(JSON.parse(String(put.body))).toMatchObject({ displayName: 'New brand', template: 'overview', attribution: true });
    expect(onchange).toHaveBeenCalled();
  });

  it('checks a logo before upload and reports server rejections', async () => {
    const { calls } = setup(brand());
    const input = await screen.findByLabelText(/Logo/);
    await fireEvent.change(input, { target: { files: [new File(['<svg/>'], 'x.svg', { type: 'image/svg+xml' })] } });
    expect(await screen.findByRole('alert')).toHaveTextContent(/PNG or JPEG/);
    expect(calls.some((c) => c.url.endsWith('/logo'))).toBe(false);
    await fireEvent.change(input, { target: { files: [new File(['not really'], 'x.png', { type: 'image/png' })] } });
    await waitFor(() => expect(calls.some((c) => c.url.endsWith('/logo'))).toBe(true));
    expect(await screen.findByRole('alert')).toHaveTextContent('logo must be a PNG or JPEG');
  });

  it('previews the client email in a sandbox and turns it on', async () => {
    const { calls } = setup(brand());
    await fireEvent.click(await screen.findByRole('button', { name: /Preview weekly report/i }));
    const frame = (await screen.findByTitle('Client email preview')) as HTMLIFrameElement;
    expect(frame.getAttribute('sandbox')).toBe('');
    expect(frame.getAttribute('srcdoc')).toContain('Rich');
    await fireEvent.click(screen.getByLabelText('Weekly report'));
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/portfolios/g-a/reports/weekly')).toBe(true));
  });
});
