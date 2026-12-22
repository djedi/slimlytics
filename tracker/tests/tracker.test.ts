import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyIgnoreToggle, createTracker, isIgnored, redactUrl, toCollectInput, trackerOptionsFromScript, IGNORE_STORAGE_KEY } from '../src/index';

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('privacy', () => {
  beforeEach(() => {
    Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
  });

  it('redacts sensitive query values and preserves safe parameters', () => {
    expect(redactUrl('https://app.test/a?utm_source=email&token=secret&email=a%40b.com#x'))
      .toBe('https://app.test/a?utm_source=email&token=%5BREDACTED%5D&email=%5BREDACTED%5D');
  });

  it('does not track when DNT is enabled', async () => {
    Object.defineProperty(navigator, 'doNotTrack', { value: '1', configurable: true });
    const send = vi.fn();
    const tracker = createTracker({ writeKey: 'key', endpoint: '/api/collect', transport: send });
    tracker.page();
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('sends a privacy-reduced event when GPC is enabled', async () => {
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true });
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({
      writeKey: 'key',
      endpoint: '/api/collect',
      transport: send,
      autoTrack: false
    });
    tracker.event('signup', { email: 'private@example.com', plan: 'pro' });
    await tracker.flush();

    expect(send).toHaveBeenCalledOnce();
    expect(send.mock.calls[0][1].events[0]).toMatchObject({ privacyControl: 'gpc' });
    expect(toCollectInput(send.mock.calls[0][1].events[0])).toMatchObject({
      name: 'signup',
      privacyControl: 'gpc',
      properties: {}
    });
  });

  it('can explicitly deny collection under GPC', async () => {
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true });
    const send = vi.fn();
    const tracker = createTracker({
      writeKey: 'key',
      transport: send,
      autoTrack: false,
      gpcMode: 'deny'
    });
    tracker.page();
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
  });
});

describe('tracker', () => {
  beforeEach(() => {
    Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
    history.replaceState({}, '', '/start?token=nope&utm_source=test');
  });
  afterEach(() => vi.useRealTimers());

  it('is cookieless, batches unique page and custom events, and supports consent', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'wk_1', endpoint: '/collect', transport: send, autoTrack: false });
    tracker.page();
    tracker.page();
    tracker.event('signup', { plan: 'pro' });
    await tracker.flush();
    const [url, payload] = send.mock.calls[0];
    expect(url).toBe('/collect/wk_1');
    expect(payload.events).toHaveLength(3);
    expect(new Set(payload.events.map((event: { id: string }) => event.id)).size).toBe(3);
    expect(payload.events[0].url).not.toContain('nope');
    expect(document.cookie).toBe('');
    tracker.consent(false);
    tracker.event('blocked');
    await tracker.flush();
    expect(send).toHaveBeenCalledTimes(1);
  });

  it('tracks SPA navigation, downloads and outbound links without form values', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'wk', transport: send, autoTrack: true, autoEvents: { outbound: true, downloads: true }, batchInterval: 10_000 });
    // Auto-track flushes the first pageview immediately.
    await tick();
    expect(send).toHaveBeenCalled();
    history.pushState({}, '', '/next');
    await tick();
    const download = document.createElement('a');
    download.href = '/report.pdf';
    download.textContent = 'report';
    document.body.append(download);
    download.addEventListener('click', (click) => click.preventDefault());
    download.click();
    const outbound = document.createElement('a');
    outbound.href = 'https://outside.test/path';
    document.body.append(outbound);
    outbound.addEventListener('click', (click) => click.preventDefault());
    outbound.click();
    const form = document.createElement('form');
    form.innerHTML = '<input value="private">';
    document.body.append(form);
    form.dispatchEvent(new Event('submit', { bubbles: true }));
    await tracker.flush();
    const events = send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; name?: string }>);
    expect(events.some((event) => event.type === 'page')).toBe(true);
    expect(events.some((event) => event.name === 'download')).toBe(true);
    expect(events.some((event) => event.name === 'outbound')).toBe(true);
    expect(JSON.stringify(events)).not.toContain('private');
    tracker.destroy();
  });

  it('bootstraps options from installation script attributes', () => {
    const script = document.createElement('script');
    script.dataset.writeKey = 'wk_anti';
    script.dataset.endpoint = 'https://analytics.example/api/e';
    script.dataset.autoTrack = 'false';
    script.dataset.respectDnt = 'true';
    script.dataset.consent = 'denied';

    expect(trackerOptionsFromScript(script)).toEqual({
      writeKey: 'wk_anti',
      endpoint: 'https://analytics.example/api/e',
      autoTrack: false,
      respectDnt: true,
      gpcMode: 'reduce',
      consent: 'denied'
    });
    expect(trackerOptionsFromScript(document.createElement('script'))).toBeUndefined();
  });

  it('can send to an exact first-party beacon path without appending the write key', async () => {
    const urls: string[] = [];
    const tracker = createTracker({
      writeKey: 'site-key',
      endpoint: '/0d31360a3101',
      appendWriteKey: false,
      autoTrack: false,
      transport: async (url) => { urls.push(url); return true; }
    });
    tracker.page();
    await tracker.flush();
    expect(urls).toEqual(['/0d31360a3101']);
    tracker.destroy();
  });
});

describe('default transport', () => {
  it('maps queued events to the collector API contract', () => {
    const mapped = toCollectInput({
      id: 'event-1',
      type: 'event',
      name: 'signup',
      timestamp: '2026-07-29T00:00:00Z',
      url: 'https://example.com/thanks',
      properties: { plan: 'pro' }
    });
    expect(mapped).toMatchObject({
      name: 'signup',
      occurredAt: '2026-07-29T00:00:00Z',
      url: 'https://example.com/thanks',
      properties: { plan: 'pro' }
    });
  });

  it('prefers fetch with JSON content-type over sendBeacon', async () => {
    const beacon = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, 'sendBeacon', { value: beacon, configurable: true });
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(null, { status: 202 }));
    const tracker = createTracker({ writeKey: 'wk', autoTrack: false });
    tracker.event('ping');
    await tracker.flush();
    expect(fetchSpy).toHaveBeenCalledOnce();
    expect(fetchSpy.mock.calls[0][1]).toMatchObject({
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      keepalive: true,
      credentials: 'omit'
    });
    expect(beacon).not.toHaveBeenCalled();
  });

  it('flags browsers driven by automation so the collector can discard them', () => {
    Object.defineProperty(navigator, 'webdriver', { value: true, configurable: true });
    try {
      const mapped = toCollectInput({ id: 'event-3', type: 'page', timestamp: '2026-07-29T00:00:00Z', url: 'https://example.com/' });
      expect(mapped.webdriver).toBe(true);
      expect(mapped.trackerVersion).toBe('1.4.0');
    } finally {
      Object.defineProperty(navigator, 'webdriver', { value: false, configurable: true });
    }
  });

  it('omits the automation flag for ordinary browsers', () => {
    Object.defineProperty(navigator, 'webdriver', { value: false, configurable: true });
    const mapped = toCollectInput({ id: 'event-4', type: 'page', timestamp: '2026-07-29T00:00:00Z', url: 'https://example.com/' });
    expect(mapped).not.toHaveProperty('webdriver');
    expect(JSON.stringify(mapped)).not.toContain('webdriver');
  });

  it('omits blank referrers from the collector payload', () => {
    const mapped = toCollectInput({
      id: 'event-2',
      type: 'page',
      timestamp: '2026-07-29T00:00:00Z',
      url: 'https://example.com/',
      referrer: '   '
    });
    expect(mapped.referrer).toBeUndefined();
  });
});

describe('ignore my visits', () => {
  beforeEach(() => {
    // Node 25+ ships an empty global localStorage that shadows jsdom's; use the real one.
    const storage = (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage;
    Object.defineProperty(window, 'localStorage', { value: storage, configurable: true });
    window.localStorage.clear();
    history.replaceState(null, '', '/');
  });
  afterEach(() => {
    window.localStorage.clear();
    history.replaceState(null, '', '/');
  });

  it('turns ignore on and off from the URL fragment and strips the marker', () => {
    history.replaceState(null, '', '/pricing?plan=pro#slimlytics-ignore');
    expect(applyIgnoreToggle()).toBe(true);
    expect(window.localStorage.getItem(IGNORE_STORAGE_KEY)).toBe('true');
    expect(location.hash).toBe('');
    expect(location.pathname + location.search).toBe('/pricing?plan=pro');

    history.replaceState(null, '', '/#slimlytics-ignore=off');
    expect(applyIgnoreToggle()).toBe(false);
    expect(window.localStorage.getItem(IGNORE_STORAGE_KEY)).toBeNull();
  });

  it('applies the fragment even when autoTrack is disabled', async () => {
    history.replaceState(null, '', '/#slimlytics-ignore');
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false });
    expect(window.localStorage.getItem(IGNORE_STORAGE_KEY)).toBe('true');
    expect(tracker.page()).toBeUndefined();
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('honors the opt-out in memory when localStorage cannot be written', () => {
    const setItem = vi.spyOn(window.localStorage, 'setItem').mockImplementation(() => { throw new Error('quota'); });
    const removeItem = vi.spyOn(window.localStorage, 'removeItem').mockImplementation(() => { throw new Error('blocked'); });
    history.replaceState(null, '', '/#slimlytics-ignore');
    expect(applyIgnoreToggle()).toBe(true);
    expect(isIgnored()).toBe(true);
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    expect(applyIgnoreToggle()).toBe(false);
    setItem.mockRestore();
    removeItem.mockRestore();
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    applyIgnoreToggle();
  });

  it('applies the toggle on same-document hash navigation', () => {
    const tracker = createTracker({ writeKey: 'key', transport: vi.fn().mockResolvedValue(true), autoTrack: false });
    history.replaceState(null, '', '/#slimlytics-ignore');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(isIgnored()).toBe(true);
    expect(location.hash).toBe('');
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(isIgnored()).toBe(false);
    tracker.destroy();
  });

  it('discards events queued before an opt-out so resuming cannot replay them', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('before-opt-out');
    window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
    await tracker.flush();
    window.localStorage.removeItem(IGNORE_STORAGE_KEY);
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('does not requeue a batch that was in flight when the browser opted out', async () => {
    let settle!: (ok: boolean) => void;
    const send = vi.fn().mockImplementationOnce(() => new Promise<boolean>((resolve) => { settle = resolve; }))
      .mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('in-flight');
    const pending = tracker.flush();
    history.replaceState(null, '', '/#slimlytics-ignore');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    settle(false);
    await pending;
    await tracker.flush();
    expect(send).toHaveBeenCalledTimes(1);
    tracker.destroy();
  });

  it('records one pageview when SPA navigation resumes tracking', async () => {
    window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, batchSize: 50 });
    history.pushState({}, '', '/#slimlytics-ignore=off');
    await new Promise((resolve) => setTimeout(resolve, 0));
    await tracker.flush();
    const pages = send.mock.calls.flatMap(([, payload]) => payload.events).filter((item) => item.type === 'page');
    expect(pages).toHaveLength(1);
    tracker.destroy();
  });

  it('never retries via a beacon that can expose the full first-party Referer', async () => {
    history.replaceState({}, '', '/start?token=private');
    const beacon = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, 'sendBeacon', { value: beacon, configurable: true });
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('offline'));
    const tracker = createTracker({ writeKey: 'key', autoTrack: false, endpoint: '/collect' });
    tracker.page();
    await tracker.flush();
    tracker.destroy();
    expect(fetchSpy.mock.calls[0][1]?.referrerPolicy).toBe('origin');
    expect(beacon).not.toHaveBeenCalled();
  });

  it('does not fall back to sendBeacon after opting out mid-fetch', async () => {
    const beacon = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, 'sendBeacon', { value: beacon, configurable: true });
    let fail!: (error: Error) => void;
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
    const tracker = createTracker({ writeKey: 'key', autoTrack: false });
    tracker.event('in-flight');
    const pending = tracker.flush();
    window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
    fail(new Error('network'));
    await pending;
    expect(beacon).not.toHaveBeenCalled();
    fetchSpy.mockRestore();
    tracker.destroy();
  });

  it('does not fall back to sendBeacon when an opt-out and resume happen mid-fetch', async () => {
    const beacon = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, 'sendBeacon', { value: beacon, configurable: true });
    let fail!: (error: Error) => void;
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
    const tracker = createTracker({ writeKey: 'key', autoTrack: false });
    tracker.event('in-flight');
    const pending = tracker.flush();
    history.replaceState(null, '', '/#slimlytics-ignore');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    fail(new Error('network'));
    await pending;
    expect(beacon).not.toHaveBeenCalled();
    fetchSpy.mockRestore();
    tracker.destroy();
  });

  it('honors the opt-out carried by a hashchange event even if the hash already moved on', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('before-opt-out');
    history.replaceState(null, '', '/');
    window.dispatchEvent(new HashChangeEvent('hashchange', { newURL: `${location.origin}/#slimlytics-ignore` }));
    await tracker.flush();
    expect(isIgnored()).toBe(true);
    expect(tracker.event('after-opt-out')).toBeUndefined();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('applies a fragment set via pushState before manual tracking calls', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false });
    history.pushState({}, '', '/#slimlytics-ignore');
    expect(tracker.page()).toBeUndefined();
    expect(isIgnored()).toBe(true);
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('applies a fragment set via pushState before flushing queued events', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('queued');
    history.pushState({}, '', '/#slimlytics-ignore');
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('invalidates an in-flight batch when flush() sees a pushState opt-out', async () => {
    const beacon = vi.fn().mockReturnValue(true);
    Object.defineProperty(navigator, 'sendBeacon', { value: beacon, configurable: true });
    let fail!: (error: Error) => void;
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(() => new Promise((_, reject) => { fail = reject; }));
    const tracker = createTracker({ writeKey: 'key', autoTrack: false });
    tracker.event('in-flight');
    const pending = tracker.flush();
    history.pushState({}, '', '/#slimlytics-ignore');
    void tracker.flush();
    expect(isIgnored()).toBe(true);
    window.localStorage.removeItem(IGNORE_STORAGE_KEY);
    fail(new Error('network'));
    await pending;
    expect(beacon).not.toHaveBeenCalled();
    fetchSpy.mockRestore();
    tracker.destroy();
  });

  it('does not requeue a batch after an opt-out detected by the transport and a later resume', async () => {
    const settles: Array<(ok: boolean) => void> = [];
    const send = vi.fn().mockImplementation(() => new Promise<boolean>((resolve) => { settles.push(resolve); }));
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('in-flight');
    const pending = tracker.flush();
    history.pushState({}, '', '/#slimlytics-ignore');
    applyIgnoreToggle(); // as defaultTransport's fallback check would
    history.pushState({}, '', '/#slimlytics-ignore=off');
    expect(tracker.event('after-resume')).toBeDefined();
    settles[0](false);
    await pending;
    send.mockResolvedValue(true);
    await tracker.flush();
    const names = send.mock.calls.slice(1).flatMap(([, payload]) => payload.events).map((item) => item.name);
    expect(names).toEqual(['after-resume']);
    tracker.destroy();
  });

  it('does not let a delayed hashchange overwrite a newer choice', async () => {
    window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false });
    history.replaceState(null, '', '/#slimlytics-ignore=off');
    const staleResume = new HashChangeEvent('hashchange', { newURL: `${location.origin}/#slimlytics-ignore=off` });
    await new Promise((resolve) => setTimeout(resolve, 2));
    tracker.page();
    history.pushState({}, '', '/#slimlytics-ignore');
    tracker.page();
    expect(isIgnored()).toBe(true);
    window.dispatchEvent(staleResume);
    expect(isIgnored()).toBe(true);
    tracker.destroy();
  });

  it('discards the queue for a cross-tab opt-out even if that tab already resumed', async () => {
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false, batchSize: 50 });
    tracker.event('before-opt-out');
    window.dispatchEvent(new StorageEvent('storage', { key: IGNORE_STORAGE_KEY, newValue: 'true' }));
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('leaves unrelated fragments alone', () => {
    history.replaceState(null, '', '/docs#install');
    expect(applyIgnoreToggle()).toBe(false);
    expect(location.hash).toBe('#install');
  });

  it('does not send anything while the browser is ignored', async () => {
    window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
    expect(isIgnored()).toBe(true);
    const send = vi.fn().mockResolvedValue(true);
    const tracker = createTracker({ writeKey: 'key', transport: send, autoTrack: false });
    expect(tracker.page()).toBeUndefined();
    expect(tracker.event('signup')).toBeUndefined();
    await tracker.flush();
    expect(send).not.toHaveBeenCalled();
    tracker.destroy();
  });

  it('tracks normally when storage is unavailable', () => {
    const spy = vi.spyOn(window.localStorage, 'getItem').mockImplementation(() => { throw new Error('blocked'); });
    expect(isIgnored()).toBe(false);
    spy.mockRestore();
  });
});
