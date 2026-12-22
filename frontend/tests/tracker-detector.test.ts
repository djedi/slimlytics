import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import TrackerDetector from '../src/lib/components/marketing/TrackerDetector.svelte';
import { buildReport, detectVendors, normalizeCheckUrl } from '../src/lib/tracker-detector';
import Page from '../src/routes/(marketing)/tools/tracker-check/+page.svelte';
import MarketingFooter from '../src/lib/components/marketing/MarketingFooter.svelte';

vi.mock('$app/env/public', () => ({ PUBLIC_API_BASE_URL: undefined }));

const ga4 =`<script async src="https://www.googletagmanager.com/gtag/js?id=G-PRIVATE42"></script>
<script>gtag('config', 'G-PRIVATE42');</script>
<script defer src="https://plausible.io/js/script.js"></script>
<input name="email" value="visitor@example.com">`;

describe('browser tracker detector', () => {
  it('counts Amplitude SDKs but not replay plugins as analytics loaders', () => {
    const sdk = '<script src="https://cdn.amplitude.com/libs/analytics-browser-2.0.0-min.js.gz"></script>';
    const plugin = '<script src="https://cdn.amplitude.com/libs/plugin-session-replay-browser-1.0.0-min.js.gz"></script>';
    expect(detectVendors(sdk + plugin)[0].loaderCount).toBe(1);
    expect(detectVendors(sdk + sdk)[0].loaderCount).toBe(2);
  });
  it('distinguishes Google Ads from GA4 even when both load gtag.js', () => {
    const ads = `<script src="https://www.googletagmanager.com/gtag/js?id=AW-123456"></script><script>gtag('config', 'AW-123456')</script>`;
    expect(detectVendors(ads).map(v => v.category)).toEqual(['advertising']);
    const mixed = detectVendors(ads + '<script src="https://www.googletagmanager.com/gtag/js?id=G-TEST123"></script>');
    expect(mixed.map(v => v.id)).toEqual(['ga4', 'googleAds']);
    expect(mixed.map(v => v.loaderCount)).toEqual([1, 1]);
  });
  it('ignores inert markup, examples and data blocks', () => {
    expect(detectVendors(`<textarea>data-write-key="example"</textarea>
      <template><script src="https://plausible.io/js/script.js"></script></template>
      &lt;script src="matomo.js"&gt;<script type="application/json">"posthog.init("</script>`)).toEqual([]);
  });
  it('uses the exact signatures the server uses', () => {
    const backend = readFileSync(resolve(__dirname, '../../backend/src/tracker_signatures.json'), 'utf8');
    const frontend = readFileSync(resolve(__dirname, '../src/lib/tracker-signatures.json'), 'utf8');
    expect(frontend).toBe(backend);
  });

  it('detects vendors and findings without echoing page text', () => {
    const report = buildReport('browser', detectVendors(ga4));
    expect(report.vendors.map((vendor) => vendor.id)).toEqual(['ga4', 'plausible']);
    expect(report.findings.map((finding) => finding.id)).toEqual(expect.arrayContaining(['multipleAnalytics', 'consent']));
    const json = JSON.stringify(report);
    expect(json).not.toContain('PRIVATE42');
    expect(json).not.toContain('visitor@example.com');
    expect(report.limits.join(' ')).toMatch(/never uploaded/);
    expect(report.cta.href).toBe('/register');
  });

  it('flags duplicates, retired tags and ignores commented-out tags', () => {
    const mixed = detectVendors('<script src="//google-analytics.com/analytics.js"></script><script src="//google-analytics.com/ga.js"></script>');
    expect(mixed[0].loaderCount).toBe(2);
    const tag = '<script src="https://www.google-analytics.com/analytics.js"></script>';
    const ids = buildReport('browser', detectVendors(tag + tag)).findings.map((finding) => finding.id);
    expect(ids).toEqual(expect.arrayContaining(['duplicateTag', 'retiredVendor']));
    const empty = buildReport('browser', detectVendors(`<!-- ${tag} -->`));
    expect(empty.vendors).toEqual([]);
    expect(empty.findings.map((finding) => finding.id)).toEqual(['noTracker']);
  });

  it('points existing Slimlytics installs to the full installation check', () => {
    const report = buildReport('browser', detectVendors('<script async src="/t.js" data-write-key="k"></script>'));
    expect(report.cta.href).toBe('/app');
  });

  it('normalizes URLs like the server and rejects local destinations before any request', () => {
    expect(normalizeCheckUrl(' example.com/pricing?token=x#y ')).toBe('https://example.com/pricing');
    for (const bad of ['', 'localhost', 'http://127.0.0.1/', 'ftp://example.com', 'https://a:b@example.com', 'https://example.com:8443']) {
      expect(normalizeCheckUrl(bad), bad).toBeNull();
    }
  });
});

describe('TrackerDetector component', () => {
  beforeEach(() => cleanup());

  it('does not call a failed fetch a clean scan', async () => {
    const report = buildReport('server', []);
    report.findings = [{ id: 'page', severity: 'fail', summary: 'Unavailable' }];
    render(TrackerDetector, { fetcher: async () => Response.json(report) });
    await fireEvent.input(screen.getByLabelText(/website address/i), { target: { value: 'example.com' } });
    await fireEvent.click(screen.getByRole('button', { name: /check website/i }));
    expect(await screen.findByText('Unavailable')).toBeInTheDocument();
    expect(screen.queryByText('No trackers found')).toBeNull();
  });

  it('checks pasted HTML locally without any network request', async () => {
    const fetcher = vi.fn();
    render(TrackerDetector, { base: '/api', fetcher });
    await fireEvent.input(screen.getByLabelText(/page source/i), { target: { value: ga4 } });
    await fireEvent.click(screen.getByRole('button', { name: /check pasted html/i }));
    expect(await screen.findByText('Google Analytics 4')).toBeInTheDocument();
    expect(screen.getByText('Plausible')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /create|try slimlytics/i })).toHaveAttribute('href', '/register');
    expect(screen.getByText(/Pasted HTML is analysed in your browser/)).toBeInTheDocument();
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('asks the server only for a URL and shows its report', async () => {
    const report = buildReport('server', detectVendors('<script src="https://cdn.usefathom.com/script.js"></script>'));
    const fetcher = vi.fn(async () => new Response(JSON.stringify({ ...report, requestedUrl: 'https://example.com/' }), { status: 200, headers: { 'content-type': 'application/json' } }));
    render(TrackerDetector, { base: '/api', fetcher });
    await fireEvent.input(screen.getByLabelText(/website address/i), { target: { value: 'example.com?secret=1' } });
    await fireEvent.click(screen.getByRole('button', { name: /check website/i }));
    expect(await screen.findByText('Fathom')).toBeInTheDocument();
    expect(fetcher).toHaveBeenCalledWith('/api/tools/tracker-check', expect.objectContaining({ method: 'POST', body: JSON.stringify({ url: 'https://example.com/' }) }));
  });

  it('explains rate limits and refuses local URLs without calling the server', async () => {
    const fetcher = vi.fn(async () => new Response('{"error":"rate_limited"}', { status: 429 }));
    render(TrackerDetector, { base: '/api', fetcher });
    const input = screen.getByLabelText(/website address/i);
    await fireEvent.input(input, { target: { value: 'http://127.0.0.1' } });
    await fireEvent.click(screen.getByRole('button', { name: /check website/i }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/public website/i);
    expect(fetcher).not.toHaveBeenCalled();
    await fireEvent.input(input, { target: { value: 'example.com' } });
    await fireEvent.click(screen.getByRole('button', { name: /check website/i }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/too many checks/i);
  });
});

describe('tracker check page', () => {
  beforeEach(() => cleanup());

  it('renders the public tool and is linked from the footer', () => {
    render(Page);
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(/tracker/i);
    cleanup();
    render(MarketingFooter);
    expect(screen.getByRole('link', { name: /tracker checker/i })).toHaveAttribute('href', '/tools/tracker-check');
  });
});
