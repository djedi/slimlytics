import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  buildMilestoneReport,
  renderMilestoneSvg,
  renderPrintableHtml,
  safeReportLink,
  wrapText
} from '../src/lib/milestone-report.ts';
import MilestoneReport from '../src/lib/components/MilestoneReport.svelte';

// Keys are random per run so a leak assertion can never pass by coincidence.
const rand = () => crypto.randomUUID().replace(/-/g, '');
function fixture(visitors = 4200) {
  const writeKey = rand();
  const serverWriteKey = rand();
  const site = {
    id: 's1',
    name: 'Example Shop',
    domain: 'shop.example.test',
    writeKey,
    serverWriteKey,
    proxyKey: rand(),
    antiAdblockServer: 'caddy' as const,
    antiAdblockJsPath: '/a.js',
    antiAdblockBeaconPath: '/b'
  };
  const overview = {
    visitors,
    sessions: 5000,
    pageViews: 12345,
    bounceRate: 0.42,
    avgDuration: 95,
    change: 0.12,
    currentOnline: 3,
    trend: [
      { date: '2026-11-01', visitors: 10, pageViews: 20 },
      { date: '2026-11-28', visitors: 12, pageViews: 22 }
    ]
  };
  return { site, overview };
}
const base = { stats: ['visitors', 'pageViews'] as const, showSiteName: true, showDomain: false, attribution: true };

describe('milestone report model', () => {
  it('includes selected stats, dates and attribution', () => {
    const { site, overview } = fixture();
    const model = buildMilestoneReport(site, overview, { ...base, stats: [...base.stats] });
    expect(model.stats.map((s) => s.label)).toEqual(['Visitors', 'Page views']);
    expect(model.stats[0].value).toBe('4,200');
    expect(model.from).toBe('2026-11-01');
    expect(model.to).toBe('2026-11-28');
    expect(model.attribution).toBe('Made with Slimlytics');
    expect(model.siteLabel).toBe('Example Shop');
  });

  it('redacts the site name and domain unless chosen, and never carries keys', () => {
    const { site, overview } = fixture();
    const model = buildMilestoneReport(site, overview, { ...base, stats: ['visitors'], showSiteName: false });
    const out = renderMilestoneSvg(model) + renderPrintableHtml(model);
    expect(model.siteLabel).toBe('A website');
    for (const secret of [site.writeKey, site.serverWriteKey, site.proxyKey, site.domain, site.name, site.id]) {
      expect(out).not.toContain(secret);
    }
  });

  it('adds a sample caveat for small samples', () => {
    const { site, overview } = fixture(37);
    const model = buildMilestoneReport(site, overview, { ...base, stats: ['visitors'] });
    expect(model.caveats.join(' ')).toMatch(/small sample/i);
    const big = buildMilestoneReport(site, fixture().overview, { ...base, stats: ['visitors'] });
    expect(big.caveats.join(' ')).not.toMatch(/small sample/i);
  });

  it('keeps dates separate and both caveats visible with wide text and five large totals', () => {
    const { site, overview } = fixture(5);
    const model = buildMilestoneReport({ ...site, name: 'W'.repeat(150) }, { ...overview, pageViews: 123456789 }, {
      ...base, stats: ['visitors', 'pageViews', 'sessions', 'bounceRate', 'avgDuration'], title: '😀'.repeat(80)
    });
    expect(model.title).not.toMatch(/\p{Surrogate}/u);
    const doc = new DOMParser().parseFromString(renderMilestoneSvg(model), 'image/svg+xml');
    const visible = Array.from(doc.querySelectorAll('text'), node => node.textContent);
    expect(visible).toContain('2026-11-01 – 2026-11-28');
    expect(visible).toEqual(expect.arrayContaining(model.caveats));
    expect(doc.querySelector('text[textLength]')).not.toBeNull();
    expect(safeReportLink('https://example.test/' + 'x'.repeat(200))).toBeNull();
  });

  it.each([['human', 'People'], ['suspected', 'People + suspected bots'], ['all', 'All traffic']] as const)('labels %s traffic in every export', (traffic, label) => {
    const { site, overview } = fixture();
    const report = buildMilestoneReport(site, overview, { ...base, stats: ['visitors'] },
      { from: '2026-11-01', to: '2026-11-28', traffic });
    const svg = new DOMParser().parseFromString(renderMilestoneSvg(report), 'image/svg+xml');
    const expected = `Traffic: ${label}`;
    expect(Array.from(svg.querySelectorAll('text'), node => node.textContent).join(' ')).toContain(expected);
    expect(svg.querySelector('desc')?.textContent).toContain(expected);
    expect(renderPrintableHtml(report)).toContain(`<li>${expected}`);
  });

  it('rejects an empty stat selection', () => {
    const { site, overview } = fixture();
    expect(() => buildMilestoneReport(site, overview, { ...base, stats: [] })).toThrow(/at least one/i);
  });

  it('truncates and wraps very long names without breaking the image', () => {
    const { site, overview } = fixture();
    const long = 'W'.repeat(300);
    const model = buildMilestoneReport({ ...site, name: long }, overview, { ...base, stats: ['visitors'], title: long, branding: long });
    expect(model.title.length).toBeLessThanOrEqual(80);
    expect(model.siteLabel.length).toBeLessThanOrEqual(80);
    expect(model.branding!.length).toBeLessThanOrEqual(40);
    expect(wrapText('a '.repeat(100), 20, 2)).toHaveLength(2);
    const svg = renderMilestoneSvg(model);
    expect(new DOMParser().parseFromString(svg, 'image/svg+xml').querySelector('parsererror')).toBeNull();
  });

  it('escapes markup and produces an accessible image', () => {
    const { site, overview } = fixture();
    const model = buildMilestoneReport({ ...site, name: '<script>alert(1)</script>&' }, overview, { ...base, stats: ['visitors'] });
    const svg = renderMilestoneSvg(model);
    expect(svg).not.toContain('<script>');
    const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
    const root = doc.documentElement;
    expect(root.getAttribute('role')).toBe('img');
    expect(root.getAttribute('aria-labelledby')).toContain('mr-title');
    expect(doc.querySelector('desc')?.textContent).toContain('Visitors: 4,200');
    expect(renderPrintableHtml(model)).toContain('<table');
  });

  it('only accepts http(s) links and strips queries and fragments', () => {
    expect(safeReportLink('https://shop.example.test/blog?token=abc#x')).toBe('https://shop.example.test/blog');
    expect(safeReportLink('javascript:alert(1)')).toBeNull();
    expect(safeReportLink('https://user:pw@shop.example.test/')).toBe('https://shop.example.test/');
    expect(safeReportLink('not a url')).toBeNull();
    expect(safeReportLink('')).toBeNull();
  });
});

describe('milestone report panel', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('previews locally and never sends anything over the network', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch');
    const { site, overview } = fixture();
    render(MilestoneReport, { site, overview });
    await fireEvent.click(screen.getByRole('button', { name: /create shareable image/i }));
    expect(screen.getByRole('img', { name: /Example Shop/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByLabelText('Show site name'));
    expect(screen.queryByRole('img', { name: /Example Shop/ })).toBeNull();
    expect(document.body.innerHTML).not.toContain(site.writeKey);
    expect(screen.getByText(/nothing is published/i)).toBeInTheDocument();
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('creates a redacted print document only on request, even with no trend points', async () => {
    const { site, overview } = fixture();
    render(MilestoneReport, {
      site, overview: { ...overview, trend: [] }, period: { from: '2026-11-01', to: '2026-11-28', traffic: 'all' }
    });
    await fireEvent.click(screen.getByRole('button', { name: /create shareable image/i }));
    await fireEvent.click(screen.getByLabelText('Show site name'));
    await fireEvent.input(screen.getByLabelText(/Link \(optional\)/), { target: { value: 'https://example.test/path?token=private' } });
    expect(document.querySelector('iframe')).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: /print/i }));
    const frame = document.querySelector('iframe')!;
    expect(frame.srcdoc).toContain('Traffic: All traffic (includes bots)');
    expect(frame.srcdoc).toContain('2026-11-01 – 2026-11-28');
    expect(frame.srcdoc).toContain('href="https://example.test/path"');
    for (const value of [site.name, site.domain, site.writeKey, 'token=private']) expect(frame.srcdoc).not.toContain(value);
    frame.remove();
  });

  it('shows an error and disables export when no stat is selected', async () => {
    const { site, overview } = fixture();
    render(MilestoneReport, { site, overview });
    await fireEvent.click(screen.getByRole('button', { name: /create shareable image/i }));
    for (const box of screen.getAllByRole('checkbox', { name: /^(Visitors|Page views|Sessions|Bounce rate|Visit duration)$/ })) {
      if ((box as HTMLInputElement).checked) await fireEvent.click(box);
    }
    expect(screen.getByRole('alert')).toHaveTextContent(/at least one/i);
    expect(screen.getByRole('button', { name: /download svg/i })).toBeDisabled();
    expect(screen.getByRole('button', { name: /print/i })).toBeDisabled();
  });
});
