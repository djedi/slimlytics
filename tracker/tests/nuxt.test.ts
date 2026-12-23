import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import {
  describeDiagnostics,
  installNuxtTracking,
  nuxtAnalytics,
  resetNuxtAnalytics,
  resolveNuxtOptions,
  type NuxtRouterLike,
  type NuxtRouteLike
} from '../src/nuxt';

type Guard = (to: NuxtRouteLike, from: NuxtRouteLike, failure?: unknown) => void;
function fakeRouter() {
  const guards: Guard[] = [];
  let current: NuxtRouteLike = { path: location.pathname, fullPath: location.pathname + location.search };
  const router: NuxtRouterLike & { go(path: string, failure?: unknown): void; count(): number } = {
    get currentRoute() { return { value: current }; },
    isReady: () => Promise.resolve(),
    afterEach(guard) {
      guards.push(guard);
      return () => { guards.splice(guards.indexOf(guard), 1); };
    },
    go(fullPath, failure) {
      const url = new URL(fullPath, location.href);
      const to = { path: url.pathname, fullPath };
      const from = current;
      if (!failure) { history.pushState(null, '', fullPath); current = to; }
      for (const g of [...guards]) g(to, from, failure);
    },
    count: () => guards.length
  };
  return router;
}
const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const paths = (send: Mock<Transport>) =>
  sent(send).filter((e) => e.type === 'page').map((e) => { const u = new URL(e.url); return u.pathname + u.search; });

describe('Nuxt integration', () => {
  let writeKey: string;
  let send: Mock<Transport>;

  beforeEach(() => {
    writeKey = randomUUID();
    send = vi.fn<Transport>().mockResolvedValue(true);
    Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
    localStorage.clear();
    document.head.innerHTML = '';
    history.replaceState(null, '', '/');
  });
  afterEach(() => { resetNuxtAnalytics(); vi.restoreAllMocks(); });

  it('records the first screen and each navigation once, skipping hash, repeats and failed navigations', async () => {
    const router = fakeRouter();
    const analytics = await installNuxtTracking(router, { writeKey, transport: send });
    await installNuxtTracking(router, { writeKey, transport: send });
    expect(router.count()).toBe(1);
    router.go('/pricing?plan=pro');
    router.go('/pricing?plan=pro#faq');
    router.go('/blocked', new Error('aborted'));
    router.go('/');
    await analytics.flush();
    expect(paths(send).map((p) => p.split('?')[0])).toEqual(['/', '/pricing', '/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 3, duplicatesSkipped: 2, lastRoute: '/' });
  });

  it('exposes the installed instance for optional custom events', async () => {
    expect(nuxtAnalytics()).toBeUndefined();
    const analytics = await installNuxtTracking(fakeRouter(), { writeKey, transport: send });
    expect(nuxtAnalytics()).toBe(analytics);
    nuxtAnalytics()!.event('signup_click', { plan: 'pro' });
    await analytics.flush();
    expect(sent(send).map((e) => e.name ?? e.type)).toEqual(['page', 'signup_click']);
  });

  it('waits for consent, then counts the current screen once; revoking stops collection', async () => {
    const router = fakeRouter();
    const analytics = await installNuxtTracking(router, { writeKey, transport: send, consent: 'denied' });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
    analytics.consent('denied');
    router.go('/later');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('installs no navigation hook and sends nothing when disabled', async () => {
    const router = fakeRouter();
    const analytics = await installNuxtTracking(router, { writeKey, transport: send, disabled: true });
    router.go('/x');
    analytics.event('x');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(router.count()).toBe(0);
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('detaches old hooks on router replacement and disabling', async () => {
    const first = fakeRouter(), second = fakeRouter();
    const options = { writeKey, transport: send };
    await installNuxtTracking(first, options);
    await installNuxtTracking(second, options);
    expect(first.count()).toBe(0);
    expect(second.count()).toBe(1);
    const disabled = await installNuxtTracking(second, { ...options, disabled: true });
    second.go('/disabled');
    expect(second.count()).toBe(0);
    expect(nuxtAnalytics()).toBe(disabled);
    await disabled.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('refuses private credentials without sending or reporting them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const token = `slyt_${randomUUID()}`;
    const analytics = await installNuxtTracking(fakeRouter(), { writeKey: token, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
    expect(JSON.stringify(analytics.diagnostics())).not.toContain(token);
    expect(warn.mock.calls.flat().join(' ')).not.toContain(token);
  });

  it('names NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY when the key is missing', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = await installNuxtTracking(fakeRouter(), { writeKey: '', transport: send });
    expect(describeDiagnostics(analytics.diagnostics())).toContain('NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(warn.mock.calls.flat().join(' ')).toContain('NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY');
  });

  it('reports a duplicate script install instead of double counting', async () => {
    const script = document.createElement('script');
    script.setAttribute('data-write-key', writeKey);
    document.head.append(script);
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = await installNuxtTracking(fakeRouter(), { writeKey, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics().reason).toBe('duplicateInstall');
  });
});

describe('resolveNuxtOptions (runtimeConfig.public.slimlytics)', () => {
  it('coerces env strings from NUXT_PUBLIC_* overrides', () => {
    const key = randomUUID();
    expect(resolveNuxtOptions({ writeKey: key, endpoint: '', appendWriteKey: 'false', requireConsent: 'true', disabled: 'false' }))
      .toEqual({ writeKey: key, endpoint: '/api/collect', appendWriteKey: false, consent: 'denied', disabled: false, gpcMode: undefined });
    expect(resolveNuxtOptions(undefined)).toMatchObject({ writeKey: undefined, consent: 'granted', disabled: false, appendWriteKey: true });
    expect(resolveNuxtOptions({ disabled: true, gpcMode: 'deny' })).toMatchObject({ disabled: true, gpcMode: 'deny' });
  });

  it('rejects endpoints with credentials, query, fragment or non-HTTP schemes', () => {
    for (const endpoint of ['javascript:alert(1)', 'https://u:p@a.example/api/collect', '/api/collect?x=1', '//evil.example/c', '/c#x']) {
      expect(() => resolveNuxtOptions({ endpoint }), endpoint).toThrow(/endpoint/);
    }
    expect(resolveNuxtOptions({ endpoint: 'https://a.example/api/collect' }).endpoint).toBe('https://a.example/api/collect');
  });

  it('rejects ambiguous privacy flags and browser-normalized external paths', () => {
    expect(() => resolveNuxtOptions({ requireConsent: 'yes' })).toThrow();
    expect(() => resolveNuxtOptions({ disabled: '1' })).toThrow();
    expect(() => resolveNuxtOptions({ endpoint: '/\\example.org' })).toThrow();
  });

  it('rejects invalid gpcMode values', () => {
    expect(() => resolveNuxtOptions({ gpcMode: 'off' })).toThrow(/gpcMode/);
  });
});
