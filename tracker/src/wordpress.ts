/**
 * Browser half of the WordPress plugin (`tracker/wordpress/slimlytics`).
 *
 * Not a package entry point: it is built into one static script that the plugin enqueues after
 * rendering public settings as `<meta name="slimlytics-*">` tags. Each full page load records a first
 * page. Client-side navigation (Query Loop pagination through the Interactivity API router, or a
 * theme's own router) has no DOM event to rely on, so it is observed through the History API. The
 * router core in `./nextjs` provides deduplication, consent, disabling and diagnostics.
 */
import { installFromPage, resetDjangoTracking } from './django';
import { observeNavigation, speculative } from './history-navigation';
import { getNextAnalytics, type NextAnalytics, type NextAnalyticsOptions } from './nextjs';

export type WordPressAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

const WRITE_KEY_SETTING = 'Settings → Slimlytics → Write key';

/** Set by the WP Consent API plugin (https://wordpress.org/plugins/wp-consent-api/). */
interface ConsentApiWindow {
  wp_has_consent?: (category: string) => boolean;
  wp_consent_type?: string;
}

let stop: (() => void) | undefined;

/** Follow the visitor's "statistics" choice when a consent plugin supports the WP Consent API. */
function followConsentApi(analytics: NextAnalytics, options: WordPressAnalyticsOptions) {
  const page = window as unknown as ConsentApiWindow;
  const controller = new AbortController();
  const { signal } = controller;
  let managed = false;
  let ready = document.readyState === 'complete';
  const defaultGrant = options.consent !== 'denied' && options.consent !== false;
  let choice: boolean | undefined;
  const sync = () => {
    if (speculative()) return;
    // Without a consent type wp_has_consent() allows everything; keep waiting instead.
    if (!managed && typeof page.wp_has_consent !== 'function') {
      analytics.consent(ready && (choice ?? defaultGrant));
      return;
    }
    // The provider replaces the fallback banner once. Later explicit denials still veto it.
    if (!managed) choice = undefined;
    managed = true;
    let allowed = false;
    try {
      const type = page.wp_consent_type;
      allowed = (type === 'optin' || type === 'optout') && page.wp_has_consent?.('statistics') === true;
    } catch { /* A failing consent provider cannot authorize collection. */ }
    analytics.consent(allowed && choice !== false);
  };
  sync();
  // A later deferred provider can restore a saved choice without emitting a change.
  const onReady = () => {
    ready = true;
    sync();
    if (!speculative()) void analytics.flush();
  };
  document.addEventListener('DOMContentLoaded', onReady, { once: true, signal });
  addEventListener('load', () => { if (!ready) onReady(); }, { once: true, signal });
  document.addEventListener('prerenderingchange', sync, { once: true, signal });
  document.addEventListener('wp_listen_for_consent_change', sync, { signal });
  // Capture also covers providers dispatching a non-bubbling event on document.
  window.addEventListener('wp_consent_type_defined', sync, { capture: true, signal });
  // The choice is a cookie, so another tab can change it without any event here.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'hidden') sync();
  }, { signal });
  addEventListener('pageshow', (event) => { if (event.persisted) sync(); }, { signal });
  const consent: NextAnalytics['consent'] = (value) => {
    choice = value === true || value === 'granted';
    if (!choice) analytics.consent(false);
    else sync();
  };
  return { consent, cleanup: () => controller.abort() };
}

/** Record the current page and later client-side navigations. Safe to call repeatedly. */
export function startWordPressTracking(options: WordPressAnalyticsOptions): NextAnalytics {
  stop?.();
  stop = undefined;
  const analytics = getNextAnalytics({ ...options, consent: false, writeKeyVariable: WRITE_KEY_SETTING });
  if (analytics.diagnostics().status !== 'active') return analytics;
  const { consent, cleanup } = followConsentApi(analytics, options);
  const cleanups = [cleanup, observeNavigation(analytics)];
  stop = () => cleanups.forEach((cleanup) => cleanup());
  return { ...analytics, consent };
}

/** Start from the settings rendered by the plugin and expose `window.slimlytics`. */
export function installWordPressPage(): void {
  installFromPage(startWordPressTracking, WRITE_KEY_SETTING);
}

/** Removes the page-wide instance, listeners and API (tests). */
export function resetWordPressTracking(): void {
  stop?.();
  stop = undefined;
  resetDjangoTracking();
}
