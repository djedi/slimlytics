import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import Dashboard from '../src/routes/app/[[site]]/[[view]]/+page.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn(), replaceState: vi.fn() }));
vi.mock('$app/state', async () => {
  const { SvelteURL } = await import('svelte/reactivity');
  const url = new SvelteURL('https://fixture.test/app');
  return { page: { get params() { return { site: url.pathname.split('/')[2] }; }, url } };
});
vi.mock('$app/env/public', () => ({ PUBLIC_API_BASE_URL: '/api', PUBLIC_DEMO_MODE: 'false' }));

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
});

it('recovers from #131 in the mounted dashboard and reports subsequent focus failures', async () => {
  localStorage.setItem('slimlytics_token', `fixture.${btoa(JSON.stringify({ sub: 'fixture' }))}.test`);
  let broken = true;
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.endsWith('/sites') && broken) throw new TypeError('Illegal invocation');
    if (url.endsWith('/portfolio')) return Response.json({ favorites: [], groups: [{ id: 'g', name: 'Archive', siteIds: [] }] });
    // A successful list must remain available even when the independent summary fails.
    if (url.includes('/sites/summary?')) return new Response(null, { status: 503 });
    return Response.json(url.endsWith('/me') ? { email: 'fixture@example.test' } : []);
  });
  render(Dashboard);
  expect(screen.getByLabelText('Loading your sites')).toBeInTheDocument();
  await screen.findByText(/Illegal invocation/);
  expect(screen.queryByText('No sites yet')).toBeNull();
  broken = false;
  await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
  await screen.findByText('No sites yet');
  await fireEvent.change(await screen.findByLabelText('Portfolio filter'), { target: { value: 'group:g' } });
  expect(screen.getByRole('button', { name: 'Edit group Archive' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'Delete group Archive' })).toBeEnabled();
  // Let the independent summaries request settle before focusing a visible tab.
  await new Promise((resolve) => setTimeout(resolve, 0));
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  broken = true;
  await fireEvent(window, new Event('focus'));
  await screen.findByText(/Illegal invocation/);
  expect(screen.queryByText('No sites yet')).toBeNull();
  expect(document.querySelector('time[datetime]')).not.toBeNull();
  const other = `fixture.${btoa(JSON.stringify({ sub: 'other' }))}.test`;
  localStorage.setItem('slimlytics_token', other);
  await fireEvent(window, new StorageEvent('storage'));
  await screen.findByText('Sign in again');
  expect(document.querySelector('time[datetime]')).toBeNull();
  expect(localStorage.getItem('slimlytics_token')).toBe(other);
});

it('ignores a late failure after navigating 28 → 7 → 28 days', async () => {
  const { page } = await import('$app/state');
  localStorage.setItem('slimlytics_token', 'fixture');
  let reject!: (reason: Error) => void;
  const pending = new Promise<Response>((_, fail) => { reject = fail; });
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.endsWith('/sites') && page.url.search === '?days=7') return pending;
    if (url.endsWith('/portfolio')) return Response.json({ favorites: [], groups: [] });
    return Response.json(url.endsWith('/me') ? { email: 'fixture@example.test' } : []);
  });
  render(Dashboard);
  await screen.findByText('No sites yet');
  const fixtureUrl = page.url as URL;
  fixtureUrl.search = '?days=7';
  await screen.findByLabelText('Loading your sites');
  fixtureUrl.search = '';
  await screen.findByText('No sites yet');
  reject(new Error('obsolete range'));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(screen.queryByText(/obsolete range/)).toBeNull();
});

it('compares sites in a table with revenue per currency, remembering the layout', async () => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2026-12-01T23:59:00Z'));
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  localStorage.setItem('slimlytics_token', `fixture.${btoa(JSON.stringify({ sub: crypto.randomUUID() }))}.test`);
  const ids = [crypto.randomUUID(), crypto.randomUUID()];
  const siteRow = (id: string, name: string) => ({ id, name, domain: `${name.toLowerCase()}.example.test`, writeKey: crypto.randomUUID(), timezone: 'UTC', antiAdblockServer: 'caddy', antiAdblockJsPath: '/a.js', antiAdblockBeaconPath: '/b' });
  const summary = (siteId: string, current: number, previous: number, revenue: unknown[]) => ({ siteId, views: current * 2, visitors: { current, previous, change_percent: 0 }, currentOnline: 0, bounceRate: 0, avgDurationSeconds: 0, trend: [{ date: '2026-12-01', visitors: current, pageViews: current * 2 }], revenue });
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.endsWith('/portfolio')) return Response.json({ favorites: [], groups: [] });
    if (url.includes('/sites/summary?'))
      return Response.json([summary(ids[0], 40, 50, [{ currency: 'EUR', current: url.includes('to=2026-12-02') ? 17 : 12, previous: 4 }]), summary(ids[1], 20, 10, [])]);
    if (url.includes('/overview?')) {
      const metric = { current: 41, previous: 50 };
      return Response.json({ visitors: metric, sessions: metric, views: metric, events: metric, currentOnline: 0, trend: [] });
    }
    if (url.endsWith('/sites')) return Response.json([siteRow(ids[0], 'Shop'), siteRow(ids[1], 'Blog')]);
    return Response.json(url.endsWith('/me') ? { email: 'fixture@example.test' } : []);
  });
  render(Dashboard);
  await fireEvent.click(await screen.findByRole('button', { name: 'Table' }));
  const table = await screen.findByRole('table', { name: /Site comparison/ });
  expect(table).toHaveTextContent('€12.00');
  expect(screen.getByRole('img', { name: /Visitors by day for Shop, Blog/ })).toBeInTheDocument();
  expect(localStorage.getItem('slimlytics_portfolio_layout')).toBe('table');
  const { page } = await import('$app/state');
  const url = page.url as URL;
  url.pathname = `/app/${ids[0]}`;
  await screen.findAllByText('41');
  expect(screen.queryByRole('table', { name: /Site comparison/ })).toBeNull();
  url.pathname = '/app';
  const returned = await screen.findByRole('table', { name: /Site comparison/ });
  expect(returned).toHaveTextContent('41');
  expect(returned.querySelector('tfoot')).toHaveTextContent('€12.00');
  vi.setSystemTime(new Date('2026-12-02T00:01:00Z'));
  url.pathname = `/app/${ids[0]}`;
  await screen.findAllByText('41');
  url.pathname = '/app';
  const tomorrow = await screen.findByRole('table', { name: /Site comparison/ });
  expect(tomorrow.querySelector('tfoot')).toHaveTextContent('€17.00');
  await fireEvent.click(screen.getByRole('button', { name: 'Hide revenue' }));
  expect(screen.getByRole('table', { name: /Site comparison/ })).not.toHaveTextContent('€17.00');
  expect(localStorage.getItem('slimlytics_portfolio_revenue')).toBe('hidden');
});
