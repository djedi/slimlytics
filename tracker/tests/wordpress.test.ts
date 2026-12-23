import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import { PRIVATE_PREFIXES } from '../src/nextjs';
import type { PageBrowserApi } from '../src/django';
import { installWordPressPage, resetWordPressTracking, startWordPressTracking } from '../src/wordpress';

const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const paths = (send: Mock<Transport>) =>
  sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname);
const meta = (name: string, content: string) => {
  const m = document.createElement('meta');
  m.name = `slimlytics-${name}`;
  m.content = content;
  document.head.append(m);
};
type Page = {
  slimlytics?: PageBrowserApi;
  wp_has_consent?: (category: string) => boolean;
  wp_consent_type?: string;
};
const page = window as unknown as Page;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
/** jsdom's history.back() is asynchronous; replaceState + popstate is the state a listener sees. */
const back = (path: string) => {
  history.replaceState(null, '', path);
  dispatchEvent(new PopStateEvent('popstate'));
};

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
afterEach(() => {
  resetWordPressTracking();
  delete page.wp_has_consent;
  delete page.wp_consent_type;
  delete (document as unknown as { prerendering?: boolean }).prerendering;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('WordPress integration', () => {
  it('sends the first page promptly, without waiting for the batch timer', async () => {
    startWordPressTracking({ writeKey, transport: send });
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
  });

  it('records client-side navigation once each and Back/Forward', async () => {
    const analytics = startWordPressTracking({ writeKey, transport: send });
    startWordPressTracking({ writeKey, transport: send });
    history.pushState({}, '', '/blog/?query-1-page=2');
    history.pushState({}, '', '/blog/?query-1-page=2');
    history.pushState({}, '', '/blog/?query-1-page=2#comments');
    history.replaceState({}, '', '/blog/?query-1-page=2&sort=asc'); // refines the current screen
    back('/');
    await wait(150);
    await analytics.flush();
    await analytics.flush();
    expect(paths(send)).toEqual(['/', '/blog/', '/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 3 });
  });

  it('ignores fragment traversal after a theme refines the URL', async () => {
    const analytics = startWordPressTracking({ writeKey, transport: send });
    history.replaceState({}, '', '/?sort=asc');
    history.pushState({}, '', '/?sort=asc#comments');
    const oldURL = location.href;
    back('/?sort=asc');
    dispatchEvent(new HashChangeEvent('hashchange', { oldURL, newURL: location.href }));
    await wait(150);
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
  });

  it('does not let a pending Back timer count a subsequent push twice after refinement', async () => {
    const analytics = startWordPressTracking({ writeKey, transport: send });
    back('/old/');
    history.pushState({}, '', '/pricing/');
    history.replaceState({}, '', '/pricing/?sort=asc');
    await wait(150);
    await analytics.flush();
    await analytics.flush();
    expect(paths(send)).toEqual(['/', '/pricing/']);
  });

  it('does not count a Back navigation that the router turns into a reload', async () => {
    const analytics = startWordPressTracking({ writeKey, transport: send });
    back('/old/');
    dispatchEvent(new Event('beforeunload')); // the reloaded document counts itself
    await wait(150);
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
  });

  it('counts a prerendered page only when the visitor opens it', async () => {
    Object.defineProperty(document, 'prerendering', { value: true, configurable: true });
    const analytics = startWordPressTracking({ writeKey, transport: send });
    history.pushState({}, '', '/speculative/');
    history.pushState({}, '', '/');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    Object.defineProperty(document, 'prerendering', { value: false, configurable: true });
    document.dispatchEvent(new Event('prerenderingchange'));
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
  });

  it('waits for consent, counts the current page once, and stops when revoked', async () => {
    const analytics = startWordPressTracking({ writeKey, transport: send, consent: 'denied' });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
    analytics.consent('denied');
    history.pushState({}, '', '/later/');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('leaves history untouched and sends nothing when disabled', async () => {
    const push = history.pushState;
    const analytics = startWordPressTracking({ writeKey, transport: send, disabled: true });
    expect(history.pushState).toBe(push);
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('restores history when reset', () => {
    const push = history.pushState;
    startWordPressTracking({ writeKey, transport: send });
    expect(history.pushState).not.toBe(push);
    resetWordPressTracking();
    expect(history.pushState).toBe(push);
  });

  it('refuses private credentials without sending, reporting or logging them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    for (const prefix of PRIVATE_PREFIXES) {
      const token = prefix + randomUUID();
      const analytics = startWordPressTracking({ writeKey: token, transport: send });
      await analytics.flush();
      expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
      expect(JSON.stringify([analytics.diagnostics(), warn.mock.calls])).not.toContain(token);
    }
    expect(send).not.toHaveBeenCalled();
  });

  it('steps aside when a pasted snippet is already installed', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const snippet = document.createElement('script');
    snippet.type = 'text/plain';
    snippet.setAttribute('data-write-key', writeKey);
    document.head.append(snippet);
    const analytics = startWordPressTracking({ writeKey, transport: send });
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'duplicateInstall' });
  });
});

describe('installWordPressPage (the plugin script)', () => {
  const collector = () => {
    const fetch = vi.fn().mockResolvedValue({ ok: true, status: 202 });
    vi.stubGlobal('fetch', fetch);
    return fetch;
  };

  it('starts once from the rendered settings and exposes events and diagnostics', async () => {
    const fetch = collector();
    meta('write-key', writeKey);
    meta('endpoint', 'https://analytics.example/api/collect');
    installWordPressPage();
    const api = page.slimlytics;
    installWordPressPage();
    expect(page.slimlytics).toBe(api);
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    expect(fetch.mock.calls[0][0]).toBe(`https://analytics.example/api/collect/${writeKey}`);
    expect(fetch.mock.calls[0][1]).toMatchObject({ credentials: 'omit' });
    expect(api!.status()).toBe('Slimlytics active');
    expect(api!.diagnostics()).toMatchObject({ pageViews: 1, writeKeySuffix: writeKey.slice(-4) });
  });

  it('names the WordPress setting when the key is missing', () => {
    const fetch = collector();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    installWordPressPage();
    expect(page.slimlytics!.status()).toContain('Settings → Slimlytics');
    expect(warn.mock.calls.flat().join(' ')).toContain('Settings → Slimlytics');
    expect(fetch).not.toHaveBeenCalled();
  });

  const consentApi = (type: string | undefined, answer: () => boolean) => {
    page.wp_consent_type = type;
    page.wp_has_consent = vi.fn((category: string) => category === 'statistics' && answer());
  };

  it('follows WP withdrawal with boolean consent defaults', () => {
    consentApi('optin', () => true);
    const analytics = startWordPressTracking({ writeKey, transport: send, consent: false });
    expect(analytics.diagnostics().consent).toBe('granted');
    consentApi('optin', () => false);
    document.dispatchEvent(new Event('wp_listen_for_consent_change'));
    expect(analytics.diagnostics().consent).toBe('denied');
  });

  it('follows the WP Consent API, including withdrawal', () => {
    collector();
    let allowed = false;
    consentApi('optin', () => allowed);
    meta('write-key', writeKey);
    meta('require-consent', 'true');
    installWordPressPage();
    const { diagnostics } = page.slimlytics!;
    expect(diagnostics()).toMatchObject({ consent: 'denied', pageViews: 0 });
    allowed = true;
    document.dispatchEvent(new CustomEvent('wp_listen_for_consent_change', { detail: { statistics: 'allow' } }));
    expect(diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
    allowed = false; // withdrawn in another tab
    document.dispatchEvent(new Event('visibilitychange'));
    expect(diagnostics().consent).toBe('denied');
  });

  it('stays denied while the WP Consent API has no consent type', () => {
    collector();
    // Without a consent management plugin wp_has_consent() answers true for everything.
    consentApi(undefined, () => true);
    meta('write-key', writeKey);
    meta('require-consent', 'true');
    installWordPressPage();
    expect(page.slimlytics!.diagnostics()).toMatchObject({ consent: 'denied', pageViews: 0 });
    page.wp_consent_type = 'optin';
    document.dispatchEvent(new Event('wp_consent_type_defined'));
    expect(page.slimlytics!.diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
  });

  it('checks a later deferred consent provider at DOM ready and rejects unknown types', () => {
    collector();
    meta('write-key', writeKey);
    meta('require-consent', 'true');
    installWordPressPage();
    consentApi('optin', () => true);
    document.dispatchEvent(new Event('DOMContentLoaded'));
    expect(page.slimlytics!.diagnostics().consent).toBe('granted');
    page.wp_consent_type = 'unknown';
    document.dispatchEvent(new Event('wp_consent_type_defined'));
    expect(page.slimlytics!.diagnostics().consent).toBe('denied');
  });

  it('revokes an API grant when the consent type disappears', () => {
    collector();
    consentApi('optin', () => true);
    meta('write-key', writeKey);
    meta('require-consent', 'true');
    installWordPressPage();
    expect(page.slimlytics!.diagnostics().consent).toBe('granted');
    delete page.wp_consent_type;
    document.dispatchEvent(new Event('wp_listen_for_consent_change'));
    expect(page.slimlytics!.diagnostics().consent).toBe('denied');
  });

  it('honors provider refusal and withdrawal even with default settings', () => {
    collector();
    consentApi('optin', () => false);
    meta('write-key', writeKey);
    installWordPressPage();
    expect(page.slimlytics!.diagnostics()).toMatchObject({ consent: 'denied', pageViews: 0 });
    consentApi('optin', () => true);
    document.dispatchEvent(new Event('wp_listen_for_consent_change'));
    expect(page.slimlytics!.diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
    consentApi('optin', () => false);
    document.dispatchEvent(new Event('wp_listen_for_consent_change'));
    expect(page.slimlytics!.event('ignored')).toBeUndefined();
  });

  it('waits for deferred providers before applying the default grant', async () => {
    vi.spyOn(document, 'readyState', 'get').mockReturnValue('interactive');
    const analytics = startWordPressTracking({ writeKey, transport: send });
    consentApi('optout', () => false);
    document.dispatchEvent(new Event('DOMContentLoaded'));
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('holds provider grants and events until prerender activation', async () => {
    Object.defineProperty(document, 'prerendering', { value: true, configurable: true });
    consentApi('optin', () => true);
    const analytics = startWordPressTracking({ writeKey, transport: send, consent: false });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    Object.defineProperty(document, 'prerendering', { value: false, configurable: true });
    document.dispatchEvent(new Event('prerenderingchange'));
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
  });
});
