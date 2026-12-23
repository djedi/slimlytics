// @vitest-environment node
import { createHash, randomUUID } from 'node:crypto';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import type { ReactNativeAnalyticsOptions, ReactNativeHost } from '../src/react-native';

// React Native's runtime: `window` is the global object, but there is no document, location,
// history or addEventListener, and older releases ship a URL class that throws. The module is
// imported inside that environment so an import-time DOM access fails these tests.
type Integration = typeof import('../src/react-native');
let rn: Integration;

type Change = (state: string) => void;
function fakeHost(overrides: Partial<ReactNativeHost['Platform']> = {}) {
  const listeners: Change[] = [];
  const host: ReactNativeHost = {
    Platform: { OS: 'ios', Version: '18.2.1', isPad: false, ...overrides },
    AppState: {
      addEventListener(_type, listener) {
        listeners.push(listener);
        return { remove: () => { listeners.splice(listeners.indexOf(listener), 1); } };
      }
    },
    Dimensions: { get: () => ({ width: 393 }) }
  };
  return { host, listeners, change: (state: string) => [...listeners].forEach((l) => l(state)) };
}

const ok = (status = 202) => ({ ok: status < 300, status, json: async () => ({}) }) as Response;
type Body = { name: string; url: string; properties: object; screenWidth?: number; referrer?: string; title?: string };
let request: Mock<typeof fetch>;
const posts = () => request.mock.calls.filter(([, init]) => init?.method === 'POST');
const bodies = () => posts().map(([, init]) => JSON.parse(String(init!.body)) as Body);
const paths = () => bodies().filter((b) => b.name === 'pageview').map((b) => b.url);

describe('React Native integration', () => {
  let options: ReactNativeAnalyticsOptions;

  beforeEach(async () => {
    vi.resetModules();
    vi.stubGlobal('window', globalThis);
    vi.stubGlobal('navigator', { product: 'ReactNative' });
    vi.stubGlobal('crypto', undefined);
    request = vi.fn<typeof fetch>(async () => ok());
    vi.stubGlobal('fetch', request);
    options = { writeKey: randomUUID(), endpoint: 'https://analytics.example.com/api/collect', appOrigin: 'https://app.example.com' };
    rn = await import('../src/react-native');
    // After the import only because Vitest's own module loader needs URL.
    vi.stubGlobal('URL', class { constructor() { throw new Error('URL is not implemented'); } });
  });
  afterEach(() => {
    rn.resetReactNativeAnalytics();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('records the first screen and each navigation once', async () => {
    const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
    analytics.screen(undefined); // navigation not ready
    analytics.screen({ name: 'Home', key: 'Home-1' });
    analytics.screen({ name: 'Home', key: 'Home-1' }); // onReady + onStateChange, setParams, re-render
    analytics.screen({ name: 'Product', key: 'Product-1' });
    analytics.screen({ name: 'Product', key: 'Product-2' }); // another product pushed on top
    analytics.screen({ name: 'Home', key: 'Home-1' }); // back
    await analytics.flush();
    expect(paths()).toEqual(['Home', 'Product', 'Product', 'Home'].map((p) => `https://app.example.com/${p}`));
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 4, duplicatesSkipped: 1, lastRoute: '/Home', lastDelivery: 'accepted' });
  });

  it('never sends route keys or parameters', async () => {
    const secret = randomUUID();
    const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
    analytics.screen({ name: 'Order', key: secret, params: { token: secret } } as { name: string });
    await analytics.flush();
    expect(posts()).toHaveLength(1);
    expect(JSON.stringify(request.mock.calls)).not.toContain(secret);
    expect(JSON.stringify(analytics.diagnostics())).not.toContain(secret);
  });

  it('sends the app origin, a recognisable user agent and the screen width without cookies', async () => {
    const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
    analytics.screen({ name: 'Home' });
    await analytics.flush();
    const [url, init] = posts()[0];
    expect(url).toBe(`${options.endpoint}/${options.writeKey}`);
    expect(init).toMatchObject({
      credentials: 'omit',
      headers: { origin: 'https://app.example.com', 'user-agent': 'SlimlyticsReactNative/1.4.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X)' }
    });
    expect(bodies()[0]).toMatchObject({ screenWidth: 393, properties: {} });
    expect(bodies()[0]).not.toHaveProperty('title');
    expect(bodies()[0]).not.toHaveProperty('referrer');
  });

  it('describes Android and iPad without device models', () => {
    expect(rn.userAgent({ OS: 'android', Version: 35, constants: { Release: '15', Model: 'Phone X' } as { Release: string } }))
      .toBe('SlimlyticsReactNative/1.4.0 (Linux; Android 15)');
    expect(rn.userAgent({ OS: 'ios', Version: '18.2', isPad: true })).toBe('SlimlyticsReactNative/1.4.0 (iPad; CPU OS 18_2 like Mac OS X)');
  });

  it('attributes optional events to the current screen', async () => {
    const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
    analytics.screen({ name: 'Pricing' });
    analytics.event('signup_click', { plan: 'pro' });
    await analytics.flush();
    expect(bodies()[1]).toMatchObject({ name: 'signup_click', url: 'https://app.example.com/Pricing', properties: { plan: 'pro' } });
  });

  it('waits for consent, counts the current screen once, and drops the queue on withdrawal', async () => {
    const { host, change } = fakeHost();
    const analytics = rn.getReactNativeAnalytics({ ...options, consent: 'denied' }, host);
    analytics.screen({ name: 'Home', key: 'a' });
    analytics.screen({ name: 'Pricing', key: 'b' });
    analytics.event('ignored');
    change('background');
    await analytics.flush();
    expect(request).not.toHaveBeenCalled();
    analytics.consent('granted');
    analytics.consent('granted');
    await analytics.flush();
    expect(paths()).toEqual(['https://app.example.com/Pricing']);
    analytics.event('queued');
    analytics.consent('denied');
    analytics.screen({ name: 'Later' });
    change('background');
    await analytics.flush();
    expect(posts()).toHaveLength(1);
  });

  it('sends nothing and listens to nothing when disabled', async () => {
    const { host, listeners } = fakeHost();
    const analytics = rn.getReactNativeAnalytics({ ...options, disabled: true }, host);
    analytics.screen({ name: 'Home' });
    analytics.event('x');
    analytics.consent('granted');
    await analytics.flush();
    expect(await analytics.checkInstallation()).toEqual({ ok: false, reason: 'disabled' });
    expect(request).not.toHaveBeenCalled();
    expect(listeners).toHaveLength(0);
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('flushes when the app goes to the background, with one listener across remounts', async () => {
    const { host, listeners, change } = fakeHost();
    const analytics = rn.getReactNativeAnalytics(options, host);
    expect(rn.getReactNativeAnalytics({ ...options }, host)).toBe(analytics);
    expect(listeners).toHaveLength(1);
    analytics.screen({ name: 'Home' });
    change('inactive');
    expect(posts()).toHaveLength(0);
    change('background');
    await vi.waitFor(() => expect(posts()).toHaveLength(1));
    analytics.destroy();
    expect(listeners).toHaveLength(0);
    expect(analytics.diagnostics().status).toBe('destroyed');
    expect(rn.getReactNativeAnalytics(options, host)).not.toBe(analytics);
  });

  it('retries when offline and drops refused events', async () => {
    vi.useFakeTimers();
    const analytics = rn.getReactNativeAnalytics({ ...options, batchInterval: 100 }, fakeHost().host);
    request.mockRejectedValueOnce(new TypeError('Network request failed'));
    analytics.screen({ name: 'Home' });
    await vi.advanceTimersByTimeAsync(100);
    expect(analytics.diagnostics().lastDelivery).toBe('unreachable');
    await vi.advanceTimersByTimeAsync(100);
    expect(posts()).toHaveLength(2);
    expect(analytics.diagnostics().lastDelivery).toBe('accepted');
    request.mockResolvedValue(ok(403));
    analytics.event('refused');
    await vi.advanceTimersByTimeAsync(5_000);
    expect(posts()).toHaveLength(3);
    expect(analytics.diagnostics().lastDelivery).toBe('originRefused');
    expect(rn.describeDiagnostics(analytics.diagnostics())).toContain('Allowed origins');
  });

  it('refuses private credentials without sending or reporting them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    for (const prefix of ['slyt_', 'slrt_', 'sk_']) {
      const token = prefix + randomUUID();
      const analytics = rn.getReactNativeAnalytics({ ...options, writeKey: token }, fakeHost().host);
      analytics.screen({ name: 'Home' });
      await analytics.flush();
      expect(await analytics.checkInstallation()).toEqual({ ok: false, reason: 'privateCredential' });
      expect(JSON.stringify([analytics.diagnostics(), warn.mock.calls])).not.toContain(token);
    }
    expect(request).not.toHaveBeenCalled();
  });

  it('reports configuration problems instead of crashing the app', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const password = randomUUID();
    const cases: Array<[Partial<ReactNativeAnalyticsOptions>, string]> = [
      [{ writeKey: undefined }, 'missingWriteKey'],
      [{ writeKey: 'nope' }, 'invalidWriteKey'],
      [{ endpoint: `https://a.example/api/collect/slyt_${password}` }, 'invalidEndpoint'],
      ...[undefined, '/api/collect', 'http://analytics.example.com/api/collect', 'javascript:alert(1)', `https://u:${password}@a.example/c`, 'https://a.example/c?x=1', 'https://a.example/c#x']
        .map((endpoint): [Partial<ReactNativeAnalyticsOptions>, string] => [{ endpoint }, 'invalidEndpoint']),
      ...[undefined, 'app.example.com', 'myapp://home', 'https://app.example.com/path', 'https://a.example\r\nx-evil: 1']
        .map((appOrigin): [Partial<ReactNativeAnalyticsOptions>, string] => [{ appOrigin }, 'invalidAppOrigin'])
    ];
    for (const [change, reason] of cases) {
      const analytics = rn.getReactNativeAnalytics({ ...options, ...change }, fakeHost().host);
      analytics.screen({ name: 'Home' });
      await analytics.flush();
      expect(analytics.diagnostics(), JSON.stringify(change)).toMatchObject({ status: 'misconfigured', reason });
      expect(JSON.stringify(analytics.diagnostics())).not.toContain(password);
      expect(warn.mock.calls.flat().join(' ')).not.toContain(password);
      expect(warn.mock.lastCall?.[0]).toBe(rn.describeDiagnostics(analytics.diagnostics()));
    }
    expect(request).not.toHaveBeenCalled();
  });

  it('allows plain HTTP only for local development', () => {
    for (const host of ['localhost:8080', '10.0.2.2:8080', '192.168.1.20:8080']) {
      expect(rn.getReactNativeAnalytics({ ...options, endpoint: `http://${host}/api/collect` }, fakeHost().host).diagnostics().status).toBe('active');
    }
  });

  it('refuses platforms other than iOS and Android', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    for (const OS of ['web', 'windows', 'macos']) {
      expect(rn.getReactNativeAnalytics(options, fakeHost({ OS }).host).diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'unsupportedPlatform' });
    }
  });

  it('stops using the old origin after reconfiguration', async () => {
    const { host, listeners } = fakeHost();
    const previous = rn.getReactNativeAnalytics(options, host);
    previous.screen({ name: 'Home' });
    const next = rn.getReactNativeAnalytics({ ...options, appOrigin: 'https://other.example.com' }, host);
    expect(listeners).toHaveLength(1);
    next.screen({ name: 'Home' });
    previous.screen({ name: 'Stale' });
    next.event('tap');
    await next.flush();
    expect(bodies()[1].url).toBe('https://other.example.com/Home');
    expect(paths()).toEqual(['https://other.example.com/Home']);
    expect(posts()[0][1]!.headers).toMatchObject({ origin: 'https://other.example.com' });
  });

  describe('checkInstallation', () => {
    it('probes the collector without recording an event', async () => {
      const keyFingerprint = createHash('sha256').update(Buffer.from(options.writeKey!.replaceAll('-', ''), 'hex')).digest('base64');
      request.mockResolvedValue({ ok: true, status: 200, json: async () => ({ status: 'ok', keyFingerprint }) } as Response);
      const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
      expect(await analytics.checkInstallation()).toEqual({ ok: true });
      const [url, init] = request.mock.calls[0];
      expect(url).toBe(`${options.endpoint}/${options.writeKey}`);
      expect(init).toMatchObject({ method: 'GET', credentials: 'omit', headers: { origin: 'https://app.example.com' } });
      expect(posts()).toHaveLength(0);
      const other = rn.getReactNativeAnalytics({ ...options, writeKey: randomUUID(), appendWriteKey: false }, fakeHost().host);
      expect(await other.checkInstallation()).toEqual({ ok: false, reason: 'unknownWriteKey' });
    });

    it('explains each failure', async () => {
      const analytics = rn.getReactNativeAnalytics(options, fakeHost().host);
      for (const [status, reason] of [[403, 'originRefused'], [404, 'unknownWriteKey'], [429, 'rateLimited'], [502, 'serverError'], [400, 'rejected'], [200, 'notACollector']] as const) {
        request.mockResolvedValueOnce(ok(status));
        expect(await analytics.checkInstallation()).toEqual({ ok: false, reason });
      }
      request.mockRejectedValueOnce(new TypeError('Network request failed'));
      expect(await analytics.checkInstallation()).toEqual({ ok: false, reason: 'unreachable' });
    });
  });

  it('builds safe paths from screen names', () => {
    const id = randomUUID();
    expect(rn.screenPath('Product Details')).toBe('/Product%20Details');
    expect(rn.screenPath('/(tabs)/users/[id]')).toBe('/users/[id]');
    expect(rn.screenPath('/')).toBe('/');
    // A concrete path passed by mistake: identifiers, query strings and fragments are dropped.
    expect(rn.screenPath(`/users/42/${id}/me@example.com?token=${id}#x`)).toBe('/users/:id/:id/:id');
    expect(rn.screenPath('\ud800')).toBe('/:id');
  });
});
