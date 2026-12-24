import { readFileSync } from 'node:fs';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient } from '../src/lib/api';
import {
  SHARE_METRICS,
  badgeSnippets,
  badgeUrl,
  embedSnippet,
  fetchShared,
  shareUrl,
  statusLabel,
  unlockShared,
  type ShareLink,
  type SharedView
} from '../src/lib/shares';
import ShareLinksSettings from '../src/lib/components/ShareLinksSettings.svelte';
import SharedDashboard from '../src/lib/components/SharedDashboard.svelte';

// Synthetic fixtures only; tokens and passwords are generated per run.
const randomToken = () => Array.from(crypto.getRandomValues(new Uint8Array(32)), (b) => (b % 36).toString(36)).join('').slice(0, 43);

const link = (extra: Partial<ShareLink> = {}): ShareLink => ({
  id: crypto.randomUUID(),
  kind: 'public',
  label: 'Public dashboard',
  tokenHint: '…abcd',
  metrics: ['visitors', 'pageViews'],
  rangeDays: 28,
  hasPassword: false,
  expiresAt: null,
  attribution: true,
  status: 'active',
  revokedAt: null,
  lastViewedAt: null,
  createdAt: '2026-12-01T00:00:00Z',
  ...extra
});

type Unlocked = Extract<SharedView, { locked: false }>;
const view = (extra: Partial<Unlocked> = {}): Unlocked => ({
  locked: false,
  kind: 'public',
  label: 'Fixture stats',
  siteName: 'fixture.example.test',
  attribution: true,
  metrics: ['visitors', 'trend', 'pages'],
  range: { from: '2026-12-01', to: '2026-12-02', days: 2 },
  data: {
    stats: { visitors: { current: 12, previous: 6, changePercent: 100 } },
    trend: [
      { date: '2026-12-01', visitors: 5, pageViews: 9 },
      { date: '2026-12-02', visitors: 7, pageViews: 11 }
    ],
    reports: { pages: [{ value: '/pricing', views: 9, visitors: 5 }] }
  },
  ...extra
});

const json = (value: unknown, status = 200) =>
  new Response(JSON.stringify(value), { status, headers: { 'content-type': 'application/json' } });

afterEach(cleanup);

describe('share helpers', () => {
  it('does not send capability URLs to first-party analytics', () => {
    const html = readFileSync('src/app.html', 'utf8');
    const script = html.split('<!-- Slimlytics first-party tracker (dogfood) -->')[1].split('</script>')[0];
    for (const path of ['/share/test', '/embed/test', '/%73hare/test', '/app']) {
      const appendChild = vi.fn();
      Function('location', 'document', script.split('<script>')[1])({ pathname: path }, { createElement: () => ({ dataset: {} }), head: { appendChild } });
      expect(appendChild).toHaveBeenCalledTimes(path === '/app' ? 1 : 0);
    }
  });
  it('builds stats and embed URLs and an iframe snippet that escapes nothing unsafe', () => {
    const token = randomToken();
    expect(shareUrl('https://stats.example.test/', 'public', token)).toBe(`https://stats.example.test/share/${token}`);
    expect(shareUrl('https://stats.example.test', 'embed', token)).toBe(`https://stats.example.test/embed/${token}`);
    const snippet = embedSnippet('https://stats.example.test', token, 'A "quoted" <label>');
    expect(snippet).toContain(`src="https://stats.example.test/embed/${token}"`);
    expect(snippet).toContain('title="A &quot;quoted&quot; &lt;label&gt;"');
    expect(snippet).toContain('referrerpolicy="no-referrer"');
  });

  it('normalizes trailing slashes for both anonymous endpoints', async () => {
    const token = randomToken();
    const fetcher = vi.fn(async (_url: RequestInfo | URL) => json({}, 200));
    await fetchShared('/api/', token, null, fetcher);
    await unlockShared('https://example.test/api/', token, randomToken(), fetcher);
    expect(fetcher.mock.calls.map(([url]) => url)).toEqual([
      `/api/shared/${token}`, `https://example.test/api/shared/${token}/unlock`
    ]);
  });

  it('only offers aggregate metrics', () => {
    const keys = SHARE_METRICS.map((metric) => metric.key);
    expect(keys).toContain('pages');
    for (const privateField of ['visitorsList', 'events', 'export', 'stream', 'goals']) expect(keys).not.toContain(privateField);
  });

  it('labels link status', () => {
    expect(statusLabel(link())).toBe('Active');
    expect(statusLabel(link({ status: 'revoked' }))).toBe('Revoked');
    expect(statusLabel(link({ status: 'expired' }))).toBe('Expired');
  });

  it('fetches shared views without credentials and passes the unlock header', async () => {
    const token = randomToken();
    const access = randomToken();
    const fetcher = vi.fn(async () => json(view()));
    await fetchShared('/api', token, access, fetcher as unknown as typeof fetch);
    const [url, init] = fetcher.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe(`/api/shared/${token}`);
    expect(init.credentials).toBe('omit');
    const headers = init.headers as Record<string, string>;
    expect(headers['x-share-access']).toBe(access);
    expect(headers.authorization).toBeUndefined();
  });

  it('reports a missing or revoked link and a wrong password', async () => {
    const token = randomToken();
    await expect(fetchShared('/api', token, null, (async () => json({}, 404)) as unknown as typeof fetch)).rejects.toThrow(/no longer available/);
    await expect(unlockShared('/api', token, randomToken(), (async () => json({}, 401)) as unknown as typeof fetch)).rejects.toThrow(/password/i);
  });
});

describe('ShareLinksSettings', () => {
  function fakeApi(links: ShareLink[]) {
    const calls: { url: string; method: string; body?: Record<string, unknown> }[] = [];
    const token = randomToken();
    const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
      const body = init.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ url, method: init.method ?? 'GET', body });
      if (init.method === 'POST' && url.endsWith('/shares')) return json({ ...link({ ...body, hasPassword: Boolean(body.password) }), token }, 201);
      if (url.endsWith('/revoke')) return json({ ...links[0], status: 'revoked' });
      return json({ shares: links, limit: 50 });
    });
    return { api: new ApiClient('/api', fetcher as unknown as typeof fetch, false), calls, token };
  }

  it('creates a link with chosen metrics, range and password, and shows the token once', async () => {
    const { api, calls, token } = fakeApi([]);
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    await screen.findByText(/No share links yet/);
    await fireEvent.change(screen.getByLabelText('Link type'), { target: { value: 'client' } });
    await fireEvent.click(screen.getByLabelText('Top pages'));
    await fireEvent.change(screen.getByLabelText('Date range'), { target: { value: '7' } });
    const password = randomToken();
    await fireEvent.input(screen.getByLabelText(/Password/), { target: { value: password } });
    await fireEvent.click(screen.getByRole('button', { name: 'Create link' }));
    await screen.findByText(`https://stats.example.test/share/${token}`);
    const create = calls.find((call) => call.method === 'POST');
    expect(create?.body).toMatchObject({ kind: 'client', rangeDays: 7, password, attribution: true });
    expect(create?.body?.metrics).toEqual(expect.arrayContaining(['visitors', 'pageViews', 'trend', 'pages']));
    expect(screen.getByText(/only time this link is shown/i)).toBeTruthy();
  });

  it('clears a password with explicit null', async () => {
    const { api, calls } = fakeApi([]);
    await api.updateShareLink('site-a', 'link', { password: null });
    expect(calls[0].body).toEqual({ password: null });
  });

  it('revokes after confirmation', async () => {
    const existing = link();
    const { api, calls } = fakeApi([existing]);
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    await fireEvent.click(await screen.findByRole('button', { name: `Revoke ${existing.label}` }));
    await waitFor(() => expect(calls.some((call) => call.url.endsWith(`/shares/${existing.id}/revoke`))).toBe(true));
    await screen.findByText('Revoked');
  });

  it('explains that viewers cannot publish', async () => {
    const { api, calls } = fakeApi([]);
    render(ShareLinksSettings, { siteId: 'site-a', canManage: false, api, origin: 'https://stats.example.test' });
    expect(screen.getByText(/Only the site's owners and admins/)).toBeTruthy();
    expect(calls).toHaveLength(0);
  });
});

describe('SharedDashboard', () => {
  // bind:clientWidth in TrafficChart needs ResizeObserver, which jsdom lacks.
  globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} } as unknown as typeof ResizeObserver;

  it('renders only the shared metrics with attribution', () => {
    render(SharedDashboard, { view: view(), embed: false });
    expect(screen.getByText('Fixture stats')).toBeTruthy();
    expect(screen.getByText('12')).toBeTruthy();
    expect(screen.getByText('/pricing')).toBeTruthy();
    expect(screen.queryByText('Sessions')).toBeNull();
    expect(screen.queryByText('Bounce rate')).toBeNull();
    expect(screen.getByRole('link', { name: /Slimlytics/ })).toBeTruthy();
  });

  it('omits attribution when the owner turned it off', () => {
    render(SharedDashboard, { view: view({ attribution: false }), embed: true });
    expect(screen.queryByRole('link', { name: /Slimlytics/ })).toBeNull();
  });
});

describe('milestone badges', () => {
  function fakeApi() {
    const calls: { url: string; method: string; body?: Record<string, unknown> }[] = [];
    const token = randomToken();
    const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
      const body = init.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ url, method: init.method ?? 'GET', body });
      if (init.method === 'POST') return json({ ...link({ ...body, label: body.label ?? 'visitors · 30 days' }), token }, 201);
      return json({ shares: [], limit: 50 });
    });
    return { api: new ApiClient('/api', fetcher as unknown as typeof fetch, false), calls, token };
  }

  it('builds badge URLs against relative or absolute API bases', () => {
    const token = randomToken();
    expect(badgeUrl('https://stats.example.test/', '/api/', token)).toBe(`https://stats.example.test/api/shared/${token}/badge.svg`);
    expect(badgeUrl('https://app.example.test', 'https://api.example.test/api', token)).toBe(`https://api.example.test/api/shared/${token}/badge.svg`);
  });

  it('makes escaped HTML and Markdown embed code with an optional attribution link', () => {
    const token = randomToken();
    const withLink = badgeSnippets('https://stats.example.test', '/api', token, 'A "quoted" <label>', true);
    expect(withLink.html).toContain(`src="https://stats.example.test/api/shared/${token}/badge.svg"`);
    expect(withLink.html).toContain('alt="A &quot;quoted&quot; &lt;label&gt; traffic milestone badge"');
    expect(withLink.html).toContain('href="https://stats.example.test/"');
    expect(withLink.html).toContain('referrerpolicy="no-referrer"');
    expect(withLink.markdown).toBe(`[![A "quoted" \\<label\\> traffic milestone badge](https://stats.example.test/api/shared/${token}/badge.svg)](https://stats.example.test/)`);
    const plain = badgeSnippets('https://stats.example.test', '/api', token, 'Visitors', false);
    expect(plain.html.startsWith('<img ')).toBe(true);
    expect(plain.html).not.toContain('href');
    expect(plain.markdown).toBe(`![Visitors traffic milestone badge](https://stats.example.test/api/shared/${token}/badge.svg)`);
  });

  it('creates a milestone badge with one metric and no password, then offers copyable code', async () => {
    const { api, calls, token } = fakeApi();
    const writeText = vi.fn(async (_text: string) => {});
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test', apiBase: '/api' });
    await screen.findByText(/No share links yet/);
    await fireEvent.change(screen.getByLabelText('Link type'), { target: { value: 'badge' } });
    expect(screen.queryByLabelText(/Password/)).toBeNull();
    expect(screen.queryByLabelText('Top pages')).toBeNull();
    expect((screen.getByLabelText(/Show milestone only/) as HTMLInputElement).checked).toBe(true);
    await fireEvent.click(screen.getByLabelText('Page views'));
    await fireEvent.click(screen.getByRole('button', { name: 'Create badge' }));
    const preview = (await screen.findByAltText(/traffic milestone badge/)) as HTMLImageElement;
    expect(preview.src).toBe(`https://stats.example.test/api/shared/${token}/badge.svg`);
    const create = calls.find((call) => call.method === 'POST');
    expect(create?.body).toEqual({ kind: 'badge', metrics: ['pageViews'], rangeDays: 28, precision: 'milestone', attribution: true, expiresAt: null });
    await fireEvent.click(screen.getByRole('button', { name: 'Copy HTML' }));
    expect(writeText).toHaveBeenCalledWith(expect.stringContaining(`/api/shared/${token}/badge.svg`));
    await screen.findByText('Copied');
  });

  it('sends exact precision only when the owner opts in', async () => {
    const { api, calls } = fakeApi();
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    await screen.findByText(/No share links yet/);
    await fireEvent.change(screen.getByLabelText('Link type'), { target: { value: 'badge' } });
    await fireEvent.click(screen.getByLabelText(/Show the exact total/));
    await fireEvent.click(screen.getByRole('button', { name: 'Create badge' }));
    await waitFor(() => expect(calls.find((call) => call.method === 'POST')?.body).toMatchObject({ precision: 'exact', metrics: ['visitors'] }));
  });

  it('recovers from an invalid badge expiry without publishing', async () => {
    const { api, calls } = fakeApi();
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    await screen.findByText(/No share links yet/);
    await fireEvent.change(screen.getByLabelText('Link type'), { target: { value: 'badge' } });
    const expiry = screen.getByLabelText(/Expires/);
    await fireEvent.input(expiry, { target: { value: '10000-01-01' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Create badge' }));
    expect(await screen.findByRole('alert')).toBeTruthy();
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
    await fireEvent.input(expiry, { target: { value: '' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Create badge' }));
    expect(await screen.findByAltText(/traffic milestone badge/)).toBeTruthy();
  });

  it('shows a badge creation failure', async () => {
    const fetcher = vi.fn(async (_url: string, init: RequestInit = {}) =>
      init.method === 'POST' ? json({ error: 'badges are public images and cannot have a password' }, 400) : json({ shares: [], limit: 50 }));
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch, false);
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    await screen.findByText(/No share links yet/);
    await fireEvent.change(screen.getByLabelText('Link type'), { target: { value: 'badge' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Create badge' }));
    expect((await screen.findByRole('alert')).textContent).toBeTruthy();
    expect(screen.queryByAltText(/traffic milestone badge/)).toBeNull();
  });

  it('lists badges with their precision', async () => {
    const fetcher = vi.fn(async () => json({ shares: [link({ kind: 'badge', metrics: ['visitors'], precision: 'exact', label: 'Launch' })], limit: 50 }));
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch, false);
    render(ShareLinksSettings, { siteId: 'site-a', canManage: true, api, origin: 'https://stats.example.test' });
    expect(await screen.findByText(/Traffic badge · /)).toBeTruthy();
    expect(screen.getByText(/exact total/)).toBeTruthy();
  });
});
