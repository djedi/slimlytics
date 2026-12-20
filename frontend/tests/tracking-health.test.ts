import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient, type CollectionHealth, type InstallationReport } from '../src/lib/api.ts';
import TrackingHealthCard from '../src/lib/components/TrackingHealthCard.svelte';
import { cadenceHeadline, cadenceTone, sortChecks } from '../src/lib/tracking-health.ts';

afterEach(cleanup);

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

const outage: CollectionHealth = {
  acceptedTotal: 4200,
  rejectedTotal: 0,
  lastAcceptedAt: '2026-12-20T08:00:00Z',
  cadence: {
    state: 'outage',
    lastEventAt: '2026-12-20T08:00:00Z',
    silentMinutes: 180,
    typicalGapMinutes: 1,
    expectedEvents: 120,
    windowEvents: 20000,
    rejecting: false,
    summary: 'Likely outage: no events for 3 h, although recent traffic predicts about 120.',
    remedies: ['Run the installation check to test the script, proxy routes, CSP and keys on the live page.']
  }
};

const report: InstallationReport = {
  checkedAt: '2026-12-20T11:00:00Z',
  requestedUrl: 'https://example.com/',
  finalUrl: 'https://www.example.com/',
  cadence: outage.cadence!,
  checks: [
    { id: 'page', status: 'pass', summary: 'Fetched https://www.example.com/.' },
    { id: 'csp', status: 'fail', summary: 'The page’s Content-Security-Policy blocks the tracker (connect-src).', remedy: "Update the Content-Security-Policy to allow 'self' in connect-src." },
    { id: 'spa', status: 'skip', summary: 'No client-side router detected; each page load is tracked.' },
    { id: 'duplicateScripts', status: 'warn', summary: '2 Slimlytics scripts are installed on this page.', remedy: 'Keep only the first-party snippet.' }
  ]
};

describe('tracking health helpers', () => {
  it('names each cadence state and tone', () => {
    expect(cadenceHeadline(undefined)).toBe('Waiting for events');
    expect(cadenceHeadline({ ...outage.cadence!, state: 'quiet' })).toBe('Quiet, as usual');
    expect(cadenceHeadline(outage.cadence)).toBe('Likely outage');
    expect(cadenceTone(outage.cadence)).toBe('danger');
    expect(cadenceTone({ ...outage.cadence!, state: 'healthy' })).toBe('ok');
    expect(cadenceTone({ ...outage.cadence!, state: 'delayed' })).toBe('warn');
  });

  it('puts failures first and skipped checks last', () => {
    expect(sortChecks(report.checks).map((check) => check.id)).toEqual(['csp', 'duplicateScripts', 'page', 'spa']);
  });
});

describe('ApiClient installation check', () => {
  it('posts the optional path to the site check endpoint', async () => {
    const fetcher = vi.fn().mockResolvedValue(json(report));
    const api = new ApiClient('/api', fetcher, false);
    api.setToken('session');
    await expect(api.installationCheck('s1', '/pricing')).resolves.toMatchObject({ finalUrl: 'https://www.example.com/' });
    expect(fetcher).toHaveBeenCalledWith('/api/sites/s1/installation-check', expect.objectContaining({
      method: 'POST',
      body: JSON.stringify({ path: '/pricing' })
    }));
  });
});

describe('TrackingHealthCard', () => {
  it('uses refreshed cadence after a manual check', async () => {
    const props = { health: outage, domain: 'example.com', check: vi.fn().mockResolvedValue(report) };
    const view = render(TrackingHealthCard, props);
    await fireEvent.click(view.getByRole('button'));
    await view.findByText('1 failed · 1 warning');
    await view.rerender({ ...props, health: { ...outage, cadence: { ...outage.cadence!, state: 'healthy', remedies: [] } } });
    expect(view.getByRole('heading', { name: 'Receiving events' })).toBeInTheDocument();
  });
  it('distinguishes an outage, shows the last event and its remedies', () => {
    const view = render(TrackingHealthCard, { health: outage, domain: 'example.com', check: vi.fn() });
    expect(view.getByRole('heading', { name: 'Likely outage' })).toBeInTheDocument();
    expect(view.getByText(/recent traffic predicts about 120/)).toBeInTheDocument();
    expect(view.getByText('Last event').nextElementSibling?.textContent).not.toBe('Never');
    expect(view.getByText(/Run the installation check/)).toBeInTheDocument();
  });

  it('runs a check and lists actionable failures first', async () => {
    const check = vi.fn().mockResolvedValue(report);
    const view = render(TrackingHealthCard, { health: outage, domain: 'example.com', check });
    await fireEvent.input(view.getByLabelText('Page to check'), { target: { value: '/pricing' } });
    await fireEvent.click(view.getByRole('button', { name: 'Check installation' }));
    expect(check).toHaveBeenCalledWith('/pricing');
    const items = await view.findAllByRole('listitem', { name: /check/ });
    expect(items[0]).toHaveTextContent('Content-Security-Policy');
    expect(items[0]).toHaveTextContent("allow 'self' in connect-src");
    expect(view.getByText('1 failed · 1 warning')).toBeInTheDocument();
    expect(view.getByText(/https:\/\/www\.example\.com\//, { selector: '.checked-url' })).toBeInTheDocument();
  });

  it('reports a failed or rate-limited check without losing the cadence', async () => {
    const check = vi.fn().mockRejectedValue(new Error('rate limit exceeded'));
    const view = render(TrackingHealthCard, { health: outage, domain: 'example.com', check });
    await fireEvent.click(view.getByRole('button', { name: 'Check installation' }));
    expect(await view.findByRole('alert')).toHaveTextContent('rate limit exceeded');
    expect(view.getByRole('heading', { name: 'Likely outage' })).toBeInTheDocument();
  });

  it('rejects a page outside the site before calling the API', async () => {
    const check = vi.fn();
    const view = render(TrackingHealthCard, { health: outage, domain: 'example.com', check });
    await fireEvent.input(view.getByLabelText('Page to check'), { target: { value: 'https://evil.example.net/' } });
    await fireEvent.click(view.getByRole('button', { name: 'Check installation' }));
    expect(check).not.toHaveBeenCalled();
    expect(await view.findByRole('alert')).toHaveTextContent('path on example.com');
  });
});
