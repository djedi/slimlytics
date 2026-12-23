/**
 * Next.js (App Router and Pages Router) integration core, also reused by `./sveltekit`.
 *
 * Framework-free so it can be unit tested and used without a React dependency. The React
 * component in `examples/nextjs/app/slimlytics.tsx` feeds it `usePathname()` +
 * `useSearchParams()`; Pages Router apps call `route()` from `router.events`.
 *
 * Page views come only from Next.js (`autoTrack: false`), and each
 * route is recorded once per tracker even across StrictMode double effects, re-renders and
 * scroll-restoration `replaceState` calls.
 */
import { applyIgnoreToggle, createTracker, type Consent, type EventProperties, type Tracker, type TrackerOptions } from './index';

export interface NextAnalyticsOptions extends Omit<TrackerOptions, 'writeKey' | 'autoTrack'> {
  /** The site's public write key (`NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY`). Never an API token. */
  writeKey: string | undefined;
  /** Turn collection off entirely, e.g. `process.env.NODE_ENV !== 'production'`. */
  disabled?: boolean;
  /** Env variable named in diagnostics. Defaults to `NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY`. */
  writeKeyVariable?: string;
}

export type NextAnalyticsStatus = 'active' | 'disabled' | 'misconfigured' | 'destroyed';

export interface NextAnalyticsDiagnostics {
  status: NextAnalyticsStatus;
  reason?: 'disabled' | 'duplicateInstall' | 'missingWriteKey' | 'privateCredential' | 'invalidWriteKey' | 'serverRender';
  /** Last four characters only; the full key is never reported. */
  writeKeySuffix?: string;
  endpoint: string;
  consent: 'granted' | 'denied';
  pageViews: number;
  duplicatesSkipped: number;
  lastRoute?: string;
}

export interface NextAnalytics {
  /** Record the current route. Returns the event id, or undefined when skipped or not allowed. */
  route(pathname: string, search?: string): string | undefined;
  event(name: string, properties?: EventProperties): string | undefined;
  consent(value: Consent): void;
  flush(): Promise<boolean>;
  diagnostics(): NextAnalyticsDiagnostics;
  destroy(): void;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
/** Credential prefixes that must never be used as a public write key. */
export const PRIVATE_PREFIXES = ['slyt_', 'slrt_', 'sk_', 'rk_'];

export type WriteKeyCheck = { ok: true } | { ok: false; reason: 'missingWriteKey' | 'privateCredential' | 'invalidWriteKey' };

export function validatePublicWriteKey(value: string | undefined | null): WriteKeyCheck {
  const key = value?.trim();
  if (!key) return { ok: false, reason: 'missingWriteKey' };
  if (PRIVATE_PREFIXES.some((prefix) => key.toLowerCase().startsWith(prefix))) return { ok: false, reason: 'privateCredential' };
  if (!UUID.test(key)) return { ok: false, reason: 'invalidWriteKey' };
  return { ok: true };
}

export function routeKey(pathname: string, search = ''): string {
  const query = search.startsWith('?') ? search.slice(1) : search;
  return query ? `${pathname}?${query}` : pathname;
}

const MESSAGES: Record<NonNullable<NextAnalyticsDiagnostics['reason']>, string> = {
  disabled: 'collection is disabled by configuration',
  duplicateInstall: 'a possible Slimlytics script installation was found; remove one installation to avoid double counting',
  missingWriteKey: 'set {var} to the site write key from Settings',
  privateCredential: 'an API token was supplied; use the public site write key and keep tokens on the server',
  invalidWriteKey: 'the write key must be the site UUID shown in Settings',
  serverRender: 'not running in a browser'
};

export function describeDiagnostics(d: NextAnalyticsDiagnostics, writeKeyVariable = 'NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY'): string {
  return d.reason
    ? `Slimlytics ${d.status}: ${MESSAGES[d.reason].replace('{var}', writeKeyVariable)}`
    : `Slimlytics ${d.status}`;
}

function hasScriptInstall(): boolean {
  // Generated snippets are async and may not have executed at hydration (migration 0003).
  return Array.from(document.scripts).some(script => {
    if (script.hasAttribute('data-write-key')) return true;
    if (!script.async && !script.hasAttribute('async')) return false;
    const src = script.src;
    return src.startsWith(location.origin + '/') && /^\/[a-f0-9]{12}\.js(?:[?#]|$)/.test(src.slice(location.origin.length));
  });
}

// Next Link can change only the fragment without firing hashchange or rerunning route hooks.
// Consume privacy markers synchronously before a subsequent navigation can erase them.
function observePrivacyFragments() {
  let active = true;
  const cleanups = (['pushState', 'replaceState'] as const).map(method => {
    const previous = history[method];
    const wrapped: History[typeof method] = function (this: History, ...args) {
      previous.apply(this, args);
      if (active && location.hash) applyIgnoreToggle();
    };
    history[method] = wrapped;
    return () => {
      // Never overwrite a router wrapper installed after ours.
      if (history[method] === wrapped) history[method] = previous;
    };
  });
  return () => {
    active = false;
    cleanups.forEach(cleanup => cleanup());
  };
}

interface RouteState {
  tracker: Tracker;
  pageViews: number;
  duplicatesSkipped: number;
  lastRoute?: string;
  lastRecorded?: string;
}

// Keep the unredacted deduplication key and core instance off the public API.
const detach = new WeakMap<NextAnalytics, () => RouteState>();

function createNextAnalytics(options: NextAnalyticsOptions, prior?: RouteState): NextAnalytics {
  const endpoint = options.endpoint ?? '/api/collect';
  const check = validatePublicWriteKey(options.writeKey);
  const key = check.ok ? options.writeKey!.trim() : undefined;
  let reason: NextAnalyticsDiagnostics['reason'] = !check.ok ? check.reason
    : options.disabled ? 'disabled'
    : typeof window === 'undefined' ? 'serverRender'
    : !options.pageUrl && hasScriptInstall() ? 'duplicateInstall'
    : undefined;
  let status: NextAnalyticsStatus = !check.ok ? 'misconfigured' : reason ? 'disabled' : 'active';
  let consentState: 'granted' | 'denied' = options.consent === false || options.consent === 'denied' ? 'denied' : 'granted';
  let pageViews = 0;
  let duplicatesSkipped = 0;
  // A denied tracker observes navigation but has no eligible delivery queue to hand off.
  let lastRoute = prior?.lastRoute;
  let lastRecorded: string | undefined;

  const { disabled: _disabled, writeKey: _writeKey, writeKeyVariable, ...trackerOptions } = options;
  const tracker: Tracker | undefined = status === 'active'
    ? createTracker({ ...trackerOptions, writeKey: key!, endpoint, autoTrack: false }, {
      previous: prior?.tracker,
      accepted() {
        if (prior) ({ pageViews, duplicatesSkipped, lastRoute, lastRecorded } = prior);
      },
      discarded(ids) {
        pageViews -= ids.length;
        if (lastRecorded && ids.includes(lastRecorded)) lastRecorded = undefined;
      }
    })
    : undefined;
  if (status !== 'active' && typeof console !== 'undefined' && reason !== 'serverRender' && reason !== 'disabled') {
    console.warn(describeDiagnostics({ status, reason, endpoint, consent: consentState, pageViews, duplicatesSkipped }, writeKeyVariable));
  }

  // `pageUrl` marks a host without a DOM: no scripts, History API or address bar fragments.
  const stopObserving = tracker && !options.pageUrl ? observePrivacyFragments() : undefined;
  const record = () => {
    const id = tracker?.page();
    lastRecorded = id;
    if (id) pageViews += 1;
    return id;
  };

  const analytics: NextAnalytics = {
    route(pathname, search) {
      if (!tracker) return undefined;
      tracker.syncPrivacy();
      const next = routeKey(pathname, search);
      if (next === lastRoute && lastRecorded) { duplicatesSkipped += 1; return undefined; }
      lastRoute = next;
      return record();
    },
    event(name, properties) {
      return tracker?.event(name, properties);
    },
    consent(value) {
      if (!tracker) return;
      consentState = value === true || value === 'granted' ? 'granted' : 'denied';
      tracker.syncPrivacy();
      tracker.consent(value);
      // The visitor accepted on this screen: count it once, without waiting for navigation.
      if (consentState === 'granted' && lastRoute !== undefined && !lastRecorded) record();
    },
    flush() {
      return tracker ? tracker.flush() : Promise.resolve(true);
    },
    diagnostics() {
      tracker?.syncPrivacy();
      return {
        status,
        ...(reason ? { reason } : {}),
        ...(key ? { writeKeySuffix: key.slice(-4) } : {}),
        endpoint,
        consent: consentState,
        pageViews,
        duplicatesSkipped,
        ...(lastRoute !== undefined ? { lastRoute: lastRoute.split('?')[0] } : {})
      };
    },
    destroy() {
      detach.delete(analytics);
      stopObserving?.();
      tracker?.consent(false); // Core destroy flushes; never drain a superseded configuration.
      tracker?.destroy();
      status = 'destroyed';
      reason = undefined;
    }
  };
  if (tracker) detach.set(analytics, () => {
    stopObserving?.();
    return { tracker, pageViews, duplicatesSkipped, lastRoute, lastRecorded };
  });
  return analytics;
}

let current: { signature: string; transport: TrackerOptions['transport']; site: string | undefined; deniedByDefault: boolean; analytics: NextAnalytics } | undefined;

/**
 * Reuse equivalent configuration across remounts. Custom transports must have stable identity.
 */
export function getNextAnalytics(options: NextAnalyticsOptions): NextAnalytics {
  if (typeof window === 'undefined') return createNextAnalytics(options);
  const { transport, ...settings } = options;
  const deniedByDefault = options.consent === false || options.consent === 'denied';
  // Snapshot nested settings by value, independent of object insertion order.
  const signature = JSON.stringify({
    ...settings,
    writeKey: options.writeKey?.trim(),
    disabled: Boolean(options.disabled),
    consent: deniedByDefault
  }, (_, value) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]]))
    : value);
  if (current?.signature === signature && current.transport === transport
    && current.analytics.diagnostics().status !== 'destroyed') return current.analytics;
  // Keep visitor choices across tuning changes, but never transfer a grant to another site.
  const site = options.writeKey?.trim().toLowerCase();
  const choice = current?.deniedByDefault === deniedByDefault
    ? current.analytics.diagnostics().consent : undefined;
  const consent = choice === 'denied' || current?.site === site ? choice ?? options.consent : options.consent;
  const prior = current && detach.get(current.analytics)?.();
  const analytics = createNextAnalytics({ ...options, consent }, current?.site === site ? prior : undefined);
  current?.analytics.destroy();
  current = { signature, transport, site, deniedByDefault, analytics };
  return current.analytics;
}

/** Destroys the page-wide instance (tests and hot-reload). */
export function resetNextAnalytics(): void {
  current?.analytics.destroy();
  current = undefined;
}
