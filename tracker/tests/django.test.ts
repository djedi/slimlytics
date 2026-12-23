import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import { PRIVATE_PREFIXES } from '../src/nextjs';
import { installFromPage, resetDjangoTracking, startDjangoTracking, type DjangoBrowserApi } from '../src/django';

const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const paths = (send: Mock<Transport>) =>
  sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname);
const visit = (path: string, event: string) => {
  history.pushState(null, '', path);
  // htmx dispatches on <body>; Turbo on <html>. Both bubble to document.
  document.body.dispatchEvent(new Event(event, { bubbles: true }));
};
const meta = (name: string, content: string) => {
  const m = document.createElement('meta');
  m.name = `slimlytics-${name}`;
  m.content = content;
  document.head.append(m);
};
const api = () => (window as unknown as { slimlytics?: DjangoBrowserApi }).slimlytics;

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
afterEach(() => { resetDjangoTracking(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe('Django integration', () => {
  it('sends the first page promptly, without waiting for the batch timer', async () => {
    startDjangoTracking({ writeKey, transport: send });
    await vi.waitFor(() => expect(paths(send)).toEqual(['/']));
  });

  it('records htmx and Turbo navigations once each', async () => {
    const analytics = startDjangoTracking({ writeKey, transport: send });
    startDjangoTracking({ writeKey, transport: send });
    document.dispatchEvent(new Event('turbo:load')); // Turbo also fires this on initial load
    visit('/pricing/?plan=pro', 'htmx:pushedIntoHistory');
    visit('/pricing/?plan=pro#faq', 'htmx:pushedIntoHistory');
    visit('/', 'htmx:historyRestore');
    visit('/blog/', 'turbo:load');
    await analytics.flush();
    await analytics.flush();
    expect(paths(send)).toEqual(['/', '/pricing/', '/', '/blog/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 4, duplicatesSkipped: 3 });
  });

  it('does not count hx-replace-url updates such as live search as page views', async () => {
    const analytics = startDjangoTracking({ writeKey, transport: send });
    visit('/?q=a', 'htmx:replacedInHistory');
    visit('/?q=ab', 'htmx:replacedInHistory');
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
  });

  it('never sends Django password-reset URLs', async () => {
    history.replaceState(null, '', '/accounts/reset/MQ/set-password/');
    const analytics = startDjangoTracking({ writeKey, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('waits for consent, counts the current page once, and stops when revoked', async () => {
    const analytics = startDjangoTracking({ writeKey, transport: send, consent: 'denied' });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
    analytics.consent('denied');
    visit('/later/', 'htmx:pushedIntoHistory');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('installs no navigation listeners and sends nothing when disabled', async () => {
    const add = vi.spyOn(document, 'addEventListener');
    const analytics = startDjangoTracking({ writeKey, transport: send, disabled: true });
    visit('/x/', 'htmx:pushedIntoHistory');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(add.mock.calls.map((c) => c[0])).not.toContain('htmx:pushedIntoHistory');
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('refuses private credentials without sending, reporting or logging them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    for (const prefix of PRIVATE_PREFIXES) {
      const token = prefix + randomUUID();
      const analytics = startDjangoTracking({ writeKey: token, transport: send });
      await analytics.flush();
      expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
      expect(JSON.stringify([analytics.diagnostics(), warn.mock.calls])).not.toContain(token);
    }
    expect(send).not.toHaveBeenCalled();
  });
});

describe('installFromPage (the static script)', () => {
  const collector = () => {
    const fetch = vi.fn().mockResolvedValue({ ok: true, status: 202 });
    vi.stubGlobal('fetch', fetch);
    return fetch;
  };

  it('starts from the template tag settings and exposes events and diagnostics', async () => {
    const fetch = collector();
    meta('write-key', writeKey);
    meta('endpoint', 'https://analytics.example/api/collect');
    installFromPage();
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    expect(fetch.mock.calls[0][0]).toBe(`https://analytics.example/api/collect/${writeKey}`);
    expect(fetch.mock.calls[0][1]).toMatchObject({ credentials: 'omit' });
    api()!.event('signup_click', { plan: 'pro' });
    document.dispatchEvent(new Event('visibilitychange'));
    expect(api()!.status()).toBe('Slimlytics active');
    expect(api()!.diagnostics()).toMatchObject({ pageViews: 1, writeKeySuffix: writeKey.slice(-4) });
  });

  it('starts once when the tag is rendered twice', () => {
    collector();
    meta('write-key', writeKey);
    installFromPage();
    const first = api();
    installFromPage();
    expect(api()).toBe(first);
    expect(first!.diagnostics().duplicatesSkipped).toBe(0);
  });

  it('is not fooled by an element with id="slimlytics"', () => {
    collector();
    meta('write-key', writeKey);
    vi.stubGlobal('slimlytics', document.createElement('div'));
    installFromPage();
    expect(api()!.diagnostics().status).toBe('active');
  });

  it('names the Django setting when the key is missing', () => {
    const fetch = collector();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    installFromPage();
    expect(api()!.status()).toContain("SLIMLYTICS['WRITE_KEY']");
    expect(warn.mock.calls.flat().join(' ')).toContain("SLIMLYTICS['WRITE_KEY']");
    expect(fetch).not.toHaveBeenCalled();
  });

  it('collects nothing and does not throw on unsafe settings', () => {
    const fetch = collector();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    meta('write-key', writeKey);
    meta('endpoint', `https://user:${randomUUID()}@analytics.example/collect`);
    expect(() => installFromPage()).not.toThrow();
    expect(fetch).not.toHaveBeenCalled();
    expect(warn.mock.calls.flat().join(' ')).toMatch(/endpoint/);
    expect(warn.mock.calls.flat().join(' ')).not.toContain('user:');
  });
});
