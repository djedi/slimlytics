import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import {
  describeDiagnostics,
  laravelAnalytics,
  readLaravelConfig,
  resetLaravelAnalytics,
  resolveLaravelOptions,
  startLaravelTracking
} from '../src/laravel';

const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);
const paths = (send: Mock<Transport>) =>
  sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname);
const visit = (path: string, event: string) => {
  history.pushState(null, '', path);
  document.dispatchEvent(new Event(event));
};
const meta = (name: string, content: string) => {
  const m = document.createElement('meta');
  m.name = name;
  m.content = content;
  document.head.append(m);
};

describe('Laravel integration', () => {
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
  afterEach(() => { resetLaravelAnalytics(); vi.restoreAllMocks(); });

  it('records the first page and Livewire, Inertia and Turbo navigations once each', async () => {
    const analytics = startLaravelTracking({ writeKey, transport: send });
    startLaravelTracking({ writeKey, transport: send });
    document.dispatchEvent(new Event('livewire:navigated')); // Livewire also fires this on initial load
    visit('/pricing?plan=pro', 'livewire:navigated');
    visit('/pricing?plan=pro#faq', 'livewire:navigated');
    visit('/docs', 'inertia:navigate');
    visit('/blog', 'turbo:load');
    await analytics.flush();
    expect(paths(send)).toEqual(['/', '/pricing', '/docs', '/blog']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 4, duplicatesSkipped: 3 });
  });

  it('exposes the started instance for optional custom events', async () => {
    expect(laravelAnalytics()).toBeUndefined();
    const analytics = startLaravelTracking({ writeKey, transport: send });
    expect(laravelAnalytics()).toBe(analytics);
    laravelAnalytics()!.event('signup_click', { plan: 'pro' });
    await analytics.flush();
    expect(sent(send).map((e) => e.name ?? e.type)).toEqual(['page', 'signup_click']);
  });

  it('waits for consent, then counts the current page once; revoking stops collection', async () => {
    const analytics = startLaravelTracking({ writeKey, transport: send, consent: 'denied' });
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    await analytics.flush();
    expect(paths(send)).toEqual(['/']);
    analytics.consent('denied');
    visit('/later', 'livewire:navigated');
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('installs no listeners and sends nothing when disabled', async () => {
    const add = vi.spyOn(document, 'addEventListener');
    const analytics = startLaravelTracking({ writeKey, transport: send, disabled: true });
    visit('/x', 'livewire:navigated');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(add.mock.calls.map((c) => c[0])).not.toContain('livewire:navigated');
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('detaches navigation listeners when restarted disabled', async () => {
    startLaravelTracking({ writeKey, transport: send });
    const disabled = startLaravelTracking({ writeKey, transport: send, disabled: true });
    visit('/after', 'turbo:load');
    await disabled.flush();
    expect(paths(send)).not.toContain('/after');
  });

  it('refuses private credentials without sending or reporting them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const token = `slyt_${randomUUID()}`;
    const analytics = startLaravelTracking({ writeKey: token, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
    expect(JSON.stringify(analytics.diagnostics())).not.toContain(token);
    expect(warn.mock.calls.flat().join(' ')).not.toContain(token);
  });

  it('names SLIMLYTICS_WRITE_KEY when the key is missing', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = startLaravelTracking({ writeKey: '', transport: send });
    expect(describeDiagnostics(analytics.diagnostics())).toContain('SLIMLYTICS_WRITE_KEY');
    expect(warn.mock.calls.flat().join(' ')).toContain('SLIMLYTICS_WRITE_KEY');
  });

  it('reports a duplicate script install instead of double counting', async () => {
    const script = document.createElement('script');
    script.setAttribute('data-write-key', writeKey);
    document.head.append(script);
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = startLaravelTracking({ writeKey, transport: send });
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics().reason).toBe('duplicateInstall');
  });
});

describe('readLaravelConfig and resolveLaravelOptions', () => {
  beforeEach(() => { document.head.innerHTML = ''; });

  it('reads the Blade meta tags', () => {
    const key = randomUUID();
    meta('slimlytics-write-key', key);
    meta('slimlytics-endpoint', 'https://a.example/api/collect');
    meta('slimlytics-require-consent', 'true');
    meta('slimlytics-disabled', 'false');
    expect(resolveLaravelOptions(readLaravelConfig(document))).toEqual({
      writeKey: key, endpoint: 'https://a.example/api/collect', appendWriteKey: true,
      consent: 'denied', disabled: false, gpcMode: undefined
    });
  });

  it('defaults safely when the partial is missing', () => {
    expect(readLaravelConfig(document)).toEqual({});
    expect(resolveLaravelOptions({})).toMatchObject({ writeKey: undefined, endpoint: '/api/collect', disabled: false });
  });

  it('rejects unsafe endpoints and ambiguous flags', () => {
    expect(() => resolveLaravelOptions({ endpoint: 'javascript:alert(1)' })).toThrow(/endpoint/);
    expect(() => resolveLaravelOptions({ endpoint: 'https://u:p@a.example/c' })).toThrow(/endpoint/);
    expect(() => resolveLaravelOptions({ disabled: '1' })).toThrow();
    expect(() => resolveLaravelOptions({ gpcMode: 'off' })).toThrow(/gpcMode/);
  });
});
