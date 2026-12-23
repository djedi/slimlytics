/**
 * Browser half of the Shopify theme app extension (`tracker/shopify`).
 *
 * Not a package entry point: it is built into one static script that the app embed block loads after
 * rendering public settings as `<meta name="slimlytics-*">` tags. Online Store pages are full page
 * loads; themes that change the address in place are observed through the History API, where only a
 * new path is a new page (filters and variants change the query). Collection follows Shopify's
 * Customer Privacy API and stays off while that API is unavailable.
 */
import { installFromPage, resetDjangoTracking, type PageBrowserApi } from './django';
import { observeNavigation, speculative } from './history-navigation';
import { getNextAnalytics, validatePublicWriteKey, type NextAnalytics, type NextAnalyticsOptions } from './nextjs';

export type ShopifyAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

const WRITE_KEY_SETTING = 'App embeds → Slimlytics → Write key';

/** The parts of `window.Shopify` used here (https://shopify.dev/docs/api/customer-privacy). */
interface ShopifyWindow {
  Shopify?: {
    loadFeatures?(features: Array<{ name: string; version: string }>, callback: (error?: unknown) => void): void;
    customerPrivacy?: {
      analyticsProcessingAllowed?(): boolean;
      currentVisitorConsent?(): { analytics?: string };
    };
  };
}

let stop: (() => void) | undefined;
let privacyAvailable = false;

/** A theme is not served by the collector, so a relative or browser-blocked address cannot work. */
function checkEndpoint(endpoint: string | undefined): void {
  let url: URL | undefined;
  try { url = new URL(endpoint ?? ''); } catch { /* Reject below without logging input. */ }
  if (url?.protocol === 'https:' || (url?.protocol === 'http:' && location.protocol === 'http:')) return;
  throw new Error('Slimlytics: enter the full https:// collector endpoint under App embeds → Slimlytics.');
}

function followCustomerPrivacy(analytics: NextAnalytics, options: ShopifyAnalyticsOptions) {
  const page = window as unknown as ShopifyWindow;
  const controller = new AbortController();
  const { signal } = controller;
  const explicit = options.consent === 'denied' || options.consent === false;
  let refused = false;
  let requested = false;

  const sync = () => {
    if (signal.aborted || speculative()) return;
    let allowed = false;
    privacyAvailable = false;
    try {
      const privacy = page.Shopify?.customerPrivacy;
      if (typeof privacy?.analyticsProcessingAllowed === 'function') {
        // Shopify also allows processing where no consent rule applies; `explicit` needs a real answer.
        allowed = privacy.analyticsProcessingAllowed() === true
          && (!explicit || privacy.currentVisitorConsent?.().analytics === 'yes');
        privacyAvailable = true;
      }
    } catch { /* A failing consent provider cannot authorize collection. */ }
    const before = analytics.diagnostics().pageViews;
    analytics.consent(allowed && !refused);
    // Every navigation is a new document: do not leave a newly allowed page view to the batch timer.
    if (analytics.diagnostics().pageViews > before) void analytics.flush();
  };
  const request = () => {
    if (!requested && typeof page.Shopify?.loadFeatures === 'function') {
      requested = true;
      try {
        page.Shopify.loadFeatures([{ name: 'consent-tracking-api', version: '0.1' }], sync);
      } catch { /* Stay off. */ }
    }
    sync();
  };
  request();
  // Shopify's own scripts can run after this one.
  document.addEventListener('DOMContentLoaded', request, { once: true, signal });
  addEventListener('load', request, { once: true, signal });
  document.addEventListener('prerenderingchange', sync, { once: true, signal });
  document.addEventListener('visitorConsentCollected', sync, { signal });
  // Another tab can change the choice without any event here.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'hidden') sync();
  }, { signal });
  addEventListener('pageshow', (event) => { if (event.persisted) sync(); }, { signal });

  /** Page code can refuse, or lift its own refusal. It cannot override Shopify. */
  const consent: NextAnalytics['consent'] = (value) => {
    refused = !(value === true || value === 'granted');
    sync();
    if (refused) analytics.consent(false); // Even while prerendering.
  };
  return { consent, cleanup: () => controller.abort() };
}

/** Record the current page and later client-side navigations. Safe to call repeatedly. */
export function startShopifyTracking(options: ShopifyAnalyticsOptions): NextAnalytics {
  if (!options.disabled && validatePublicWriteKey(options.writeKey).ok) checkEndpoint(options.endpoint);
  stop?.();
  stop = undefined;
  const analytics = getNextAnalytics({ ...options, consent: false, writeKeyVariable: WRITE_KEY_SETTING });
  if (analytics.diagnostics().status !== 'active') return analytics;
  const { consent, cleanup } = followCustomerPrivacy(analytics, options);
  const cleanups = [cleanup, observeNavigation(analytics, { pathOnly: true })];
  stop = () => cleanups.forEach((cleanup) => cleanup());
  return { ...analytics, consent };
}

/** Start from the settings rendered by the app embed and expose `window.slimlytics`. */
export function installShopifyPage(): void {
  const page = window as unknown as { slimlytics?: PageBrowserApi };
  const installed = page.slimlytics;
  installFromPage(startShopifyTracking, WRITE_KEY_SETTING);
  const api = page.slimlytics;
  if (!api || api === installed) return;
  const { status } = api;
  api.status = () => {
    const d = api.diagnostics();
    if (d.status !== 'active') return status();
    if (d.consent === 'denied') {
      return privacyAvailable ? 'Slimlytics active: waiting for visitor consent'
        : 'Slimlytics active, but collecting nothing: the Shopify Customer Privacy API is unavailable';
    }
    return d.pageViews ? status()
      : 'Slimlytics active, but this page was not counted: its address is withheld for privacy, or Do Not Track or #slimlytics-ignore is on';
  };
}

/** Removes the page-wide instance, listeners and API (tests). */
export function resetShopifyTracking(): void {
  stop?.();
  stop = undefined;
  privacyAvailable = false;
  resetDjangoTracking();
}
