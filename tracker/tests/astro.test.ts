import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import {
  astroAnalytics,
  describeDiagnostics,
  resetAstroAnalytics,
  slimlytics,
  startAstroTracking
} from '../src/astro';

const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const pageLoad = (path: string) => {
  history.pushState(null, '', path);
  document.dispatchEvent(new Event('astro:page-load'));
};

describe('Astro client integration', () => {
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
    resetAstroAnalytics();
    vi.restoreAllMocks();
  });

  it('records the first page and each view-transition navigation once', async () => {
    const analytics = startAstroTracking({ writeKey, transport: send });
    // ClientRouter fires astro:page-load on the first page too; it must not double count.
    document.dispatchEvent(new Event('astro:page-load'));
    startAstroTracking({ writeKey, transport: send });
    pageLoad('/pricing?plan=pro');
    pageLoad('/pricing?plan=pro#faq');
    pageLoad('/');
    await analytics.flush();
    expect(sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname)).toEqual(['/', '/pricing', '/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 3, lastRoute: '/' });
  });

  it('sends optional custom events through the started instance', async () => {
    expect(astroAnalytics()).toBeUndefined();
    const analytics = startAstroTracking({ writeKey, transport: send });
    expect(astroAnalytics()).toBe(analytics);
    astroAnalytics()!.event('signup_click', { plan: 'pro' });
    await analytics.flush();
    expect(sent(send).map((e) => e.name ?? e.type)).toEqual(['page', 'signup_click']);
  });

  it('waits for consent, then counts the current page once; revoking stops collection', async () => {
    const analytics = startAstroTracking({ writeKey, transport: send, consent: 'denied' });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    document.dispatchEvent(new Event('astro:page-load'));
    await analytics.flush();
    expect(sent(send).map((e) => e.type)).toEqual(['page']);
    analytics.consent('denied');
    pageLoad('/later');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('sends nothing when disabled and stops listening after reset', async () => {
    const analytics = startAstroTracking({ writeKey, transport: send, disabled: true });
    pageLoad('/a');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
    resetAstroAnalytics();
    const live = startAstroTracking({ writeKey, transport: send });
    resetAstroAnalytics();
    pageLoad('/b');
    expect(live.diagnostics().status).toBe('destroyed');
  });

  it('refuses private credentials in the browser and never reports them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const token = `slyt_${randomUUID()}`;
    const analytics = startAstroTracking({ writeKey: token, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
    expect(JSON.stringify(analytics.diagnostics())).not.toContain(token);
    expect(warn.mock.calls.flat().join(' ')).not.toContain(token);
  });

  it('names PUBLIC_SLIMLYTICS_WRITE_KEY when the key is missing', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const message = describeDiagnostics(startAstroTracking({ writeKey: '', transport: send }).diagnostics());
    expect(message).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(message).not.toContain('NEXT_PUBLIC');
  });

  it('reports a duplicate script installation instead of double counting', async () => {
    const script = document.createElement('script');
    script.setAttribute('data-write-key', writeKey);
    document.head.append(script);
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = startAstroTracking({ writeKey, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics().reason).toBe('duplicateInstall');
  });
});

describe('Astro build integration', () => {
  const setup = (options: Parameters<typeof slimlytics>[0]) => {
    const injectScript = vi.fn();
    const logger = { warn: vi.fn(), info: vi.fn() };
    slimlytics(options).hooks['astro:config:setup']({ injectScript, logger });
    return { injectScript, logger };
  };

  it('injects one page script that starts tracking with serializable public options', () => {
    const writeKey = randomUUID();
    const { injectScript } = setup({ writeKey, endpoint: 'https://analytics.example.test/api/collect' });
    expect(injectScript).toHaveBeenCalledTimes(1);
    const [stage, code] = injectScript.mock.calls[0];
    expect(stage).toBe('page');
    expect(code).toContain("from '@slimlytics/tracker/astro'");
    expect(code).toContain('startAstroTracking(');
    expect(code).toContain(JSON.stringify(writeKey));
  });

  it('keeps unknown options and malformed credentials out of injected scripts', () => {
    const options = { writeKey: 'other-private-value', serverToken: 'server-only' };
    const { injectScript, logger } = setup(options);
    expect(JSON.stringify([injectScript.mock.calls, logger.warn.mock.calls])).not.toMatch(/other-private-value|server-only/);
    expect(() => setup({ writeKey: randomUUID(), endpoint: 'https://user:password@example.test/collect' })).toThrow(/endpoint/);
  });

  it('fails the build when a private API token is configured, without echoing it', () => {
    const token = `slrt_${randomUUID()}`;
    let error: unknown;
    try {
      setup({ writeKey: token });
    } catch (e) {
      error = e;
    }
    expect(String(error)).toMatch(/API token/);
    expect(String(error)).not.toContain(token);
  });

  it('injects nothing when disabled and warns at build time when the key is missing', () => {
    expect(setup({ writeKey: randomUUID(), disabled: true }).injectScript).not.toHaveBeenCalled();
    const missing = setup({ writeKey: undefined });
    expect(missing.injectScript).toHaveBeenCalledTimes(1);
    expect(missing.logger.warn.mock.calls.flat().join(' ')).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
  });

  it('escapes option strings so they cannot break out of the injected script', () => {
    const { injectScript } = setup({ writeKey: randomUUID(), endpoint: '/api/collect</script><script>x()' });
    expect(injectScript.mock.calls[0][1]).not.toContain('</script>');
  });
});
