import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { Transport } from '../src/index';
import { describeDiagnostics as describeNext, getNextAnalytics } from '../src/nextjs';
import {
  describeDiagnostics,
  getSvelteKitAnalytics,
  recordNavigation,
  resetSvelteKitAnalytics,
  type SvelteKitNavigation
} from '../src/sveltekit';

const here = (): SvelteKitNavigation => ({ type: 'enter', to: { url: new URL(location.href) } });
const go = (path: string): SvelteKitNavigation => {
  history.pushState(null, '', path);
  return { type: 'link', to: { url: new URL(path, location.href) } };
};
const sent = (send: Mock<Transport>) =>
  send.mock.calls.flatMap((call) => call[1].events as Array<{ type: string; url: string; name?: string }>);

describe('SvelteKit integration', () => {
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
    resetSvelteKitAnalytics();
    vi.restoreAllMocks();
  });

  it('honors strict Global Privacy Control even after explicit consent', async () => {
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true });
    const analytics = getSvelteKitAnalytics({ writeKey, transport: send, gpcMode: 'deny' });
    recordNavigation(analytics, here());
    analytics.consent(true);
    analytics.event('signup_click');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
  });

  it('records the first screen and each navigation once, ignoring hash and repeat callbacks', async () => {
    const analytics = getSvelteKitAnalytics({ writeKey, transport: send });
    recordNavigation(analytics, here());
    recordNavigation(analytics, here());
    recordNavigation(analytics, go('/pricing?plan=pro'));
    recordNavigation(analytics, go('/pricing?plan=pro#faq'));
    recordNavigation(analytics, { type: 'popstate', to: null });
    recordNavigation(analytics, go('/'));
    await analytics.flush();
    expect(sent(send).filter((e) => e.type === 'page').map((e) => new URL(e.url).pathname)).toEqual(['/', '/pricing', '/']);
    expect(analytics.diagnostics()).toMatchObject({ status: 'active', pageViews: 3, duplicatesSkipped: 2, lastRoute: '/' });
  });

  it('shares one instance across remounts and sends optional custom events', async () => {
    const a = getSvelteKitAnalytics({ writeKey, transport: send });
    expect(getSvelteKitAnalytics({ writeKey, transport: send })).toBe(a);
    recordNavigation(a, here());
    a.event('signup_click', { plan: 'pro' });
    await a.flush();
    expect(sent(send).map((e) => e.name ?? e.type)).toEqual(['page', 'signup_click']);
  });

  it('waits for consent, then counts the current screen once; revoking stops collection', async () => {
    const analytics = getSvelteKitAnalytics({ writeKey, transport: send, consent: 'denied' });
    recordNavigation(analytics, here());
    analytics.event('ignored');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    analytics.consent('granted');
    recordNavigation(analytics, here());
    await analytics.flush();
    expect(sent(send).map((e) => e.type)).toEqual(['page']);
    analytics.consent('denied');
    recordNavigation(analytics, go('/later'));
    await analytics.flush();
    expect(sent(send)).toHaveLength(1);
  });

  it('sends nothing when disabled', async () => {
    const analytics = getSvelteKitAnalytics({ writeKey, transport: send, disabled: true });
    recordNavigation(analytics, here());
    analytics.event('x');
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics()).toMatchObject({ status: 'disabled', reason: 'disabled' });
  });

  it('refuses private credentials and never sends or reports them', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const token = `slyt_${randomUUID()}`;
    const analytics = getSvelteKitAnalytics({ writeKey: token, transport: send });
    recordNavigation(analytics, here());
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    const d = analytics.diagnostics();
    expect(d).toMatchObject({ status: 'misconfigured', reason: 'privateCredential' });
    expect(JSON.stringify(d)).not.toContain(token);
    expect(warn.mock.calls.flat().join(' ')).not.toContain(token);
  });

  it('names PUBLIC_SLIMLYTICS_WRITE_KEY when the key is missing', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = getSvelteKitAnalytics({ writeKey: undefined, transport: send });
    const message = describeDiagnostics(analytics.diagnostics());
    expect(message).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(message).not.toContain('NEXT_PUBLIC');
    const logged = warn.mock.calls.flat().join(' ');
    expect(logged).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(logged).not.toContain('NEXT_PUBLIC');
  });

  it('reports a duplicate script installation instead of double counting', async () => {
    const script = document.createElement('script');
    script.setAttribute('data-write-key', writeKey);
    document.head.append(script);
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const analytics = getSvelteKitAnalytics({ writeKey, transport: send });
    recordNavigation(analytics, here());
    await analytics.flush();
    expect(send).not.toHaveBeenCalled();
    expect(analytics.diagnostics().reason).toBe('duplicateInstall');
  });

  it('keeps the Next.js guidance unchanged', () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    resetSvelteKitAnalytics();
    const next = getNextAnalytics({ writeKey: '' });
    expect(describeNext(next.diagnostics())).toContain('NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY');
  });
});
