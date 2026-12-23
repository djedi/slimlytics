import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import { PRIVATE_PREFIXES } from '../src/nextjs';
import type { PageBrowserApi } from '../src/django';
import { installShopifyPage, resetShopifyTracking, startShopifyTracking } from '../src/shopify';

const endpoint = 'https://analytics.example/api/collect';
const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const paths = (send: Mock<Transport>) =>
  sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname);
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const back = (path: string) => {
  history.replaceState(null, '', path);
  dispatchEvent(new PopStateEvent('popstate'));
};
const page = window as unknown as { slimlytics?: PageBrowserApi; Shopify?: any };

/** Shopify's Customer Privacy API: absent until loadFeatures() calls back. */
function shopify({ allowed = true, answer = '', error }: { allowed?: boolean; answer?: string; error?: Error } = {}) {
  const state = { allowed, answer };
  page.Shopify = {
    loadFeatures: vi.fn((_features: unknown, callback: (error?: Error) => void) => {
      if (!error) page.Shopify.customerPrivacy = {
        analyticsProcessingAllowed: () => state.allowed,
        currentVisitorConsent: () => ({ analytics: state.answer, marketing: '', preferences: '', sale_of_data: '' })
      };
      callback(error);
    })
  };
  return state;
}
const collected = () => document.dispatchEvent(new CustomEvent('visitorConsentCollected'));

let writeKey: string;
let send: Mock<Transport>;
const start = (options = {}) => startShopifyTracking({ writeKey, endpoint, transport: send, ...options });

beforeEach(() => {
  writeKey = randomUUID();
  send = vi.fn<Transport>().mockResolvedValue(true);
  Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
  Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
  localStorage.clear();
  document.head.innerHTML = '';
  history.replaceState(null, '', '/');
});
afterEach(() => {
  resetShopifyTracking();
  delete page.Shopify;
  delete (document as unknown as { prerendering?: boolean }).prerendering;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('Shopify navigation', () => {
  it('sends the first page promptly', async () => {
    shopify();
    start();
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
    expect(page.Shopify.loadFeatures).toHaveBeenCalledWith(
      [{ name: 'consent-tracking-api', version: '0.1' }], expect.any(Function));
  });

  it('counts new addresses once, but not filters, variants or fragments', async () => {
    shopify();
    const analytics = start();
    start();
    history.pushState({}, '', '/collections/all');
    history.pushState({}, '', '/collections/all?filter.v.availability=1'); // theme facets
    history.pushState({}, '', '/collections/all?filter.v.availability=1#grid');
    back('/collections/all');
    await wait(150);
    history.pushState({}, '', '/products/mug');
    history.replaceState({}, '', '/products/mug?variant=1');
    back('/collections/all');
    await wait(150);
    await analytics.flush();
    await analytics.flush();
    expect(paths(send)).toEqual(['/', '/collections/all', '/products/mug', '/collections/all']);
  });

  it('does not count a Back navigation that the theme turns into a reload', async () => {
    shopify();
    const analytics = start();
    back('/collections/all');
    dispatchEvent(new Event('beforeunload'));
    await wait(150);
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
  });

  it('counts a prerendered page only when the visitor opens it', async () => {
    shopify();
    Object.defineProperty(document, 'prerendering', { value: true, configurable: true });
    const analytics = start();
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    Object.defineProperty(document, 'prerendering', { value: false, configurable: true });
    document.dispatchEvent(new Event('prerenderingchange'));
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
    expect(sent(send)).toHaveLength(1);
  });
});

describe('Shopify customer privacy', () => {
  it('waits for a visitor decision, counts the page once, and stops on withdrawal', async () => {
    const privacy = shopify({ allowed: false });
    const analytics = start();
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    privacy.allowed = true;
    collected();
    collected();
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
    privacy.allowed = false;
    collected();
    expect(analytics.event('ignored')).toBeUndefined();
    history.pushState({}, '', '/later');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('needs an explicit yes everywhere when consent is required', () => {
    const privacy = shopify({ allowed: true, answer: '' }); // a region without a consent rule
    const analytics = start({ consent: 'denied' });
    expect(analytics.diagnostics()).toMatchObject({ consent: 'denied', pageViews: 0 });
    privacy.answer = 'yes';
    collected();
    expect(analytics.diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
    privacy.answer = 'no';
    collected();
    expect(analytics.diagnostics().consent).toBe('denied');
  });

  it('picks up a choice made in another tab or before a restored page', () => {
    const privacy = shopify();
    const analytics = start();
    privacy.allowed = false;
    document.dispatchEvent(new Event('visibilitychange'));
    expect(analytics.diagnostics().consent).toBe('denied');
    privacy.allowed = true;
    dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
    expect(analytics.diagnostics().consent).toBe('granted');
  });

  it('lets page code refuse, but never override a Shopify refusal', () => {
    const privacy = shopify({ allowed: false });
    const analytics = start();
    analytics.consent('granted');
    expect(analytics.diagnostics().consent).toBe('denied');
    privacy.allowed = true;
    collected();
    analytics.consent('denied');
    collected();
    expect(analytics.diagnostics().consent).toBe('denied');
    analytics.consent('granted');
    expect(analytics.diagnostics().consent).toBe('granted');
  });

  it('retries when Shopify defines loadFeatures after this script', () => {
    vi.spyOn(document, 'readyState', 'get').mockReturnValue('interactive');
    const analytics = start();
    expect(analytics.diagnostics().consent).toBe('denied');
    shopify();
    document.dispatchEvent(new Event('DOMContentLoaded'));
    dispatchEvent(new Event('load'));
    expect(page.Shopify.loadFeatures).toHaveBeenCalledTimes(1);
    expect(analytics.diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
  });

  it('collects nothing when the API is missing, fails to load or throws', async () => {
    const check = async () => {
      const analytics = start();
      await analytics.flush();
      expect(analytics.diagnostics().consent).toBe('denied');
      resetShopifyTracking();
    };
    await check();
    shopify({ error: new Error('blocked') });
    await check();
    page.Shopify = { loadFeatures: () => { throw new Error('broken'); } };
    await check();
    page.Shopify = { customerPrivacy: { analyticsProcessingAllowed: () => { throw new Error('broken'); } } };
    await check();
    expect(send).not.toHaveBeenCalled();
  });
});

describe('Shopify configuration', () => {
  it('leaves history and Shopify untouched when disabled', async () => {
    shopify();
    const push = history.pushState;
    const analytics = start({ disabled: true });
    expect(history.pushState).toBe(push);
    expect(page.Shopify.loadFeatures).not.toHaveBeenCalled();
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('refuses private credentials without sending, reporting or logging them', async () => {
    shopify();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    for (const prefix of PRIVATE_PREFIXES) {
      const token = prefix + randomUUID();
      const analytics = start({ writeKey: token });
      await analytics.flush();
      expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
      expect(JSON.stringify([analytics.diagnostics(), warn.mock.calls])).not.toContain(token);
    }
    expect(send).not.toHaveBeenCalled();
  });

  it('requires a full collector address that the browser will not block', () => {
    shopify();
    for (const bad of [undefined, '/api/collect', 'http://analytics.example/api/collect']) {
      expect(() => start({ endpoint: bad })).toThrow(/full https/i);
    }
  });
});

describe('installShopifyPage (the app embed script)', () => {
  const meta = (name: string, content: string) => {
    const m = document.createElement('meta');
    m.name = `slimlytics-${name}`;
    m.content = content;
    document.head.append(m);
  };
  const install = (settings: Record<string, string> = {}) => {
    const fetch = vi.fn().mockResolvedValue({ ok: true, status: 202 });
    vi.stubGlobal('fetch', fetch);
    for (const [name, value] of Object.entries({ 'write-key': writeKey, endpoint, ...settings })) meta(name, value);
    installShopifyPage();
    return fetch;
  };

  it('starts once and exposes events and diagnostics', async () => {
    shopify();
    const fetch = install();
    const api = page.slimlytics;
    installShopifyPage();
    expect(page.slimlytics).toBe(api);
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    expect(fetch.mock.calls[0][0]).toBe(`${endpoint}/${writeKey}`);
    expect(fetch.mock.calls[0][1]).toMatchObject({ credentials: 'omit' });
    expect(api!.status()).toBe('Slimlytics active');
  });

  it('says why an active installation is not collecting', () => {
    const privacy = shopify({ allowed: false });
    install();
    expect(page.slimlytics!.status()).toMatch(/waiting for visitor consent/);
    history.replaceState(null, '', `/products/${'long-product-name-'.repeat(3)}`);
    resetShopifyTracking();
    privacy.allowed = true;
    installShopifyPage();
    expect(page.slimlytics!.status()).toMatch(/page was not counted/);
    resetShopifyTracking();
    delete page.Shopify;
    installShopifyPage();
    expect(page.slimlytics!.status()).toMatch(/Customer Privacy API is unavailable/);
  });

  it('names the Shopify setting when the key is missing', () => {
    shopify();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const fetch = install({ 'write-key': '' });
    expect(page.slimlytics!.status()).toContain('App embeds → Slimlytics');
    expect(warn.mock.calls.flat().join(' ')).toContain('App embeds → Slimlytics');
    expect(fetch).not.toHaveBeenCalled();
  });

  it('warns instead of starting when the endpoint is missing', () => {
    shopify();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    install({ endpoint: '' });
    expect(warn.mock.calls.flat().join(' ')).toMatch(/full https/i);
    expect(page.slimlytics).toBeUndefined();
  });
});
