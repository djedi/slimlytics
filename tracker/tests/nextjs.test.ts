import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import type { Transport } from '../src/index';
import { randomUUID } from 'node:crypto';
import {
  getNextAnalytics,
  resetNextAnalytics,
  validatePublicWriteKey,
  routeKey
} from '../src/nextjs';

const navigate = (path: string) => history.pushState(null, '', path);
const sentEvents = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);

describe('Next.js integration', () => {
  let writeKey: string;
  let send: Mock<Transport>;

  beforeEach(() => {
    writeKey = randomUUID();
    send = vi.fn<Transport>().mockResolvedValue(true);
    Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
    localStorage.clear();
    document.head.innerHTML = '';
    navigate('/');
  });
  afterEach(() => resetNextAnalytics());

  it('retains the current screen through tuning before consent, but not across sites', async () => {
    const options = { writeKey, transport: send, consent: false };
    getNextAnalytics(options).route('/');
    const tuned = getNextAnalytics({ ...options, batchSize: 3 });
    expect(send).not.toHaveBeenCalled();
    tuned.consent('granted');
    expect(tuned.diagnostics().pageViews).toBe(1);
    tuned.route('/');
    await tuned.flush();
    expect(sentEvents(send)).toHaveLength(1);
    expect(tuned.diagnostics().duplicatesSkipped).toBe(1);
    const other = getNextAnalytics({ ...options, writeKey: randomUUID() });
    other.consent('granted');
    await other.flush();
    expect(sentEvents(send)).toHaveLength(1);
  });

  it('records the first screen once and each navigation exactly once', async () => {
    const analytics = getNextAnalytics({ writeKey, endpoint: '/api/collect', transport: send });
    analytics.route('/', '');
    // StrictMode double effects and re-renders with the same route must not duplicate.
    getNextAnalytics({ writeKey, endpoint: '/api/collect', transport: send }).route('/', '');
    navigate('/pricing?plan=pro');
    analytics.route('/pricing', '?plan=pro');
    // Next.js also calls replaceState for scroll restoration on the same URL.
    history.replaceState({ restored: true }, '', '/pricing?plan=pro');
    analytics.route('/pricing', '?plan=pro');
    navigate('/');
    analytics.route('/', '');
    await analytics.flush();

    const pages = sentEvents(send).filter((e) => e.type === 'page');
    expect(pages.map((e) => new URL(e.url).pathname)).toEqual(['/', '/pricing', '/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 3, duplicatesSkipped: 2, lastRoute: '/' });
  });

  it.each(['pushState', 'replaceState'] as const)('honours hash-only %s without tracking history as pages', async method => {
    const push = history.pushState;
    const replace = history.replaceState;
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/');
    await analytics.flush();
    history[method](null, '', '/#slimlytics-ignore=on');
    navigate('/private');
    analytics.route('/private');
    analytics.event('private');
    await analytics.flush();
    expect(sentEvents(send)).toHaveLength(1);
    history[method](null, '', '/private#slimlytics-ignore=off');
    navigate('/public');
    await analytics.flush();
    expect(sentEvents(send)).toHaveLength(1);
    expect(analytics.route('/public')).toBeDefined();
    analytics.destroy();
    expect(history.pushState).toBe(push);
    expect(history.replaceState).toBe(replace);
  });

  it('sends optional custom events with redacted URLs', async () => {
    const analytics = getNextAnalytics({ writeKey, transport: send });
    navigate('/checkout?token=abc');
    analytics.route('/checkout', '?token=abc');
    expect(analytics.diagnostics().lastRoute).toBe('/checkout');
    analytics.event('signup', { plan: 'pro' });
    await analytics.flush();
    const events = sentEvents(send);
    expect(events.find((e) => e.type === 'event')).toMatchObject({ name: 'signup' });
    expect(events.every((e) => !e.url.includes('abc'))).toBe(true);
  });

  it('subtracts every revoked queued page but keeps dispatched pages in diagnostics', async () => {
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/');
    await analytics.flush();
    for (const path of ['/a', '/b']) {
      navigate(path);
      analytics.route(path);
    }
    analytics.event('discard');
    analytics.consent(false);
    expect(analytics.diagnostics().pageViews).toBe(1);
    analytics.consent(true);
    await analytics.flush();
    expect(sentEvents(send).map(event => new URL(event.url).pathname)).toEqual(['/', '/b']);
    expect(analytics.diagnostics().pageViews).toBe(2);
  });

  it.each([true, false])('restores only discarded screens after consent returns (flushed: %s)', async (flushed) => {
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/');
    if (flushed) await analytics.flush();
    analytics.event('discard');
    analytics.consent(false);
    analytics.consent(true);
    analytics.consent(true);
    analytics.route('/');
    await analytics.flush();
    expect(sentEvents(send).map(event => event.type)).toEqual(['page']);
  });

  it('waits for consent, then records the current screen once', async () => {
    const analytics = getNextAnalytics({ writeKey, transport: send, consent: 'denied' });
    analytics.route('/', '');
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', consent: 'denied', pageViews: 0 });

    analytics.consent('granted');
    analytics.consent('granted');
    await analytics.flush();
    expect(sentEvents(send).filter((e) => e.type === 'page')).toHaveLength(1);

    analytics.consent('denied');
    navigate('/after');
    analytics.route('/after', '');
    await analytics.flush();
    expect(sentEvents(send).filter((e) => e.type === 'page')).toHaveLength(1);
  });

  it('is a no-op when disabled, e.g. outside production', async () => {
    const analytics = getNextAnalytics({ writeKey, transport: send, disabled: true });
    analytics.route('/', '');
    analytics.event('signup');
    analytics.consent('granted');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('drops pending data when configuration switches to denied', async () => {
    getNextAnalytics({ writeKey, transport: send }).route('/');
    const denied = getNextAnalytics({ writeKey, transport: send, consent: 'denied' });
    denied.event('blocked');
    await denied.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('allows the same route after opt-out discarded its queued view', async () => {
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/');
    navigate('/#slimlytics-ignore=on');
    navigate('/#slimlytics-ignore=off');
    expect(analytics.diagnostics().pageViews).toBe(0);
    expect(analytics.route('/')).toBeDefined();
    await analytics.flush();
    expect(sentEvents(send)).toHaveLength(1);
  });

  it.each([false, true])('retries in-flight data across tuning unless revoked (%s)', async revoked => {
    send.mockResolvedValueOnce(false);
    const options = { writeKey, transport: send };
    const first = getNextAnalytics(options);
    first.route('/');
    first.event('signup');
    const flight = first.flush();
    getNextAnalytics({ ...options, batchSize: 4 });
    const next = getNextAnalytics({ ...options, batchSize: 3 });
    if (revoked) { next.consent(false); next.consent(true); }
    await flight;
    await next.flush();
    expect(send).toHaveBeenCalledTimes(revoked ? 1 : 2);
    if (!revoked) expect(send.mock.calls[1][1].events).toEqual(send.mock.calls[0][1].events);
  });

  it('honours the visitor opt-out fragment', async () => {
    navigate('/#slimlytics-ignore=on');
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('honours Do Not Track', async () => {
    Object.defineProperty(navigator, 'doNotTrack', { value: '1', configurable: true });
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/', '');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('refuses private credentials and malformed keys without crashing the app', async () => {
    const token = `slyt_${randomUUID().replaceAll('-', '')}`;
    for (const bad of [undefined, '', '  ', token, `slrt_${randomUUID()}`, 'not-a-key']) {
      resetNextAnalytics();
      const analytics = getNextAnalytics({ writeKey: bad, transport: send });
      expect(analytics.route('/', '')).toBeUndefined();
      const diagnostics = analytics.diagnostics();
      expect(diagnostics.status).toBe('misconfigured');
      expect(JSON.stringify(diagnostics)).not.toContain(token);
    }
    expect(validatePublicWriteKey(token)).toMatchObject({ ok: false, reason: 'privateCredential' });
    expect(validatePublicWriteKey(writeKey)).toEqual({ ok: true });
    await Promise.resolve();
    expect(send).not.toHaveBeenCalled();
  });

  it('reports only the write key suffix in diagnostics', () => {
    const analytics = getNextAnalytics({ writeKey, transport: send });
    const diagnostics = analytics.diagnostics();
    expect(diagnostics.writeKeySuffix).toBe(writeKey.slice(-4));
    expect(JSON.stringify(diagnostics)).not.toContain(writeKey);
  });

  it('recognizes a pending generated first-party script but not a Next chunk', () => {
    document.head.innerHTML = '<script async src="/_next/static/456bbb63bb86.js"></script>';
    expect(getNextAnalytics({ writeKey, transport: send }).diagnostics().status).toBe('active');
    resetNextAnalytics();
    document.head.innerHTML = '<script async src="/456bbb63bb86.js?v=1"></script>';
    expect(getNextAnalytics({ writeKey, transport: send }).diagnostics().reason).toBe('duplicateInstall');
  });

  it('disables itself when the script tag is also installed to avoid double counting', async () => {
    const script = document.createElement('script');
    script.dataset.writeKey = writeKey;
    document.head.append(script);
    const analytics = getNextAnalytics({ writeKey, transport: send });
    analytics.route('/', '');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'duplicateInstall' });
  });

  it('reuses equivalent settings but replaces changed collection options and transport', async () => {
    const options = { writeKey, transport: send, endpoint: '/beacon', autoEvents: { forms: true, scroll: false } };
    const first = getNextAnalytics(options);
    expect(getNextAnalytics({ ...options, autoEvents: { scroll: false, forms: true } })).toBe(first);
    const second = getNextAnalytics({ ...options, autoEvents: { forms: false, scroll: false } });
    expect(second).not.toBe(first);
    const exact = { ...options, autoEvents: { forms: false, scroll: false }, appendWriteKey: false };
    const third = getNextAnalytics(exact);
    third.route('/');
    await third.flush();
    expect(send.mock.calls[0][0]).toBe('/beacon');
    const replacement = vi.fn<Transport>().mockResolvedValue(true);
    const fourth = getNextAnalytics({ ...exact, transport: replacement });
    fourth.event('click');
    await fourth.flush();
    expect(replacement).toHaveBeenCalledOnce();
  });

  it.each([1, 10])('keeps pending conversions and route identity across tuning (batch size %i)', async batchSize => {
    const options = { writeKey, transport: send, batchSize, consent: false };
    const first = getNextAnalytics(options);
    first.consent(true);
    first.route('/');
    first.event('signup');
    const next = getNextAnalytics({ ...options, batchSize: 5, autoEvents: { forms: false } });
    next.route('/');
    await next.flush();
    expect(sentEvents(send).map(event => event.name ?? event.type)).toEqual(['page', 'signup']);
    expect(next.diagnostics().pageViews).toBe(1);
  });

  it.each([{ disabled: true }, { writeKey: randomUUID() }, { endpoint: '/other' }])('discards pending events at a collection boundary %o', async change => {
    const options = { writeKey, transport: send };
    getNextAnalytics(options).event('private');
    await getNextAnalytics({ ...options, ...change }).flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('keeps a runtime grant across batching changes without granting another site', async () => {
    const options = { writeKey, transport: send, consent: false };
    getNextAnalytics(options).consent('granted');
    const changed = getNextAnalytics({ ...options, batchSize: 10 });
    changed.route('/');
    changed.event('signup');
    await changed.flush();
    expect(sentEvents(send).map(event => event.type)).toEqual(['page', 'event']);
    const other = getNextAnalytics({ ...options, writeKey: randomUUID() });
    expect(other.route('/')).toBeUndefined();
  });

  it('keeps a visitor refusal across unrelated configuration changes', async () => {
    getNextAnalytics({ writeKey, transport: send }).consent(false);
    const changed = getNextAnalytics({ writeKey, transport: send, batchSize: 2 });
    changed.route('/');
    await changed.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('recreates the tracker when configuration changes', () => {
    const first = getNextAnalytics({ writeKey, transport: send });
    const second = getNextAnalytics({ writeKey: randomUUID(), transport: send });
    expect(second).not.toBe(first);
    expect(first.diagnostics().status).toBe('destroyed');
  });

  it('normalises route keys without fragments', () => {
    expect(routeKey('/a', '')).toBe('/a');
    expect(routeKey('/a', 'b=1')).toBe('/a?b=1');
    expect(routeKey('/a', '?b=1')).toBe('/a?b=1');
  });
});
