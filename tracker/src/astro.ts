/**
 * Astro integration: `@slimlytics/tracker/astro`.
 *
 * Two parts, no Astro dependency:
 *
 * - `slimlytics(options)` is an Astro integration for `astro.config.mjs`. At build time it rejects
 *   private API tokens and injects one bundled page script that calls `startAstroTracking`.
 * - `startAstroTracking(options)` runs in the browser. It records the first page and, with
 *   `<ClientRouter />` view transitions, every `astro:page-load` navigation once. It reuses the
 *   router core from `./nextjs` (deduplication, consent, disabling and diagnostics).
 */
import {
  describeDiagnostics as describeWith,
  getNextAnalytics,
  resetNextAnalytics,
  validatePublicWriteKey,
  type NextAnalytics,
  type NextAnalyticsDiagnostics,
  type NextAnalyticsOptions,
  type NextAnalyticsStatus
} from './nextjs';

export { validatePublicWriteKey };
export type AstroAnalytics = NextAnalytics;
export type AstroAnalyticsDiagnostics = NextAnalyticsDiagnostics;
export type AstroAnalyticsStatus = NextAnalyticsStatus;
export type AstroAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

const WRITE_KEY_VARIABLE = 'PUBLIC_SLIMLYTICS_WRITE_KEY';
const PAGE_LOAD = 'astro:page-load';

let stopListening: (() => void) | undefined;
let started: AstroAnalyticsOptions | undefined;

/**
 * The instance started by the integration, for page scripts (custom events, consent banners).
 * Undefined until `startAstroTracking` has run.
 */
export function astroAnalytics(): AstroAnalytics | undefined {
  return started && getAstroAnalytics(started);
}

/** Page-wide instance; equivalent options return the same object. */
export function getAstroAnalytics(options: AstroAnalyticsOptions): AstroAnalytics {
  return getNextAnalytics({ ...options, writeKeyVariable: WRITE_KEY_VARIABLE });
}

/** Record the current page (fragments ignored, repeats deduplicated). */
export function recordPageLoad(analytics: AstroAnalytics): string | undefined {
  return typeof location === 'undefined' ? undefined : analytics.route(location.pathname, location.search);
}

/**
 * Start tracking in the browser: records the current page and listens for view-transition
 * navigations. Safe to call repeatedly; only one listener is installed.
 */
export function startAstroTracking(options: AstroAnalyticsOptions): AstroAnalytics {
  const analytics = getAstroAnalytics(options);
  if (typeof document === 'undefined') return analytics;
  started = options;
  recordPageLoad(analytics);
  if (!stopListening) {
    // Resolve the live instance so a reconfigured tracker keeps receiving navigations.
    const onPageLoad = () => { const live = astroAnalytics(); if (live) recordPageLoad(live); };
    document.addEventListener(PAGE_LOAD, onPageLoad);
    stopListening = () => document.removeEventListener(PAGE_LOAD, onPageLoad);
  }
  return analytics;
}

export function describeDiagnostics(d: AstroAnalyticsDiagnostics): string {
  return describeWith(d, WRITE_KEY_VARIABLE);
}

/** Destroys the page-wide instance and listener (tests and hot module replacement). */
export function resetAstroAnalytics(): void {
  stopListening?.();
  stopListening = undefined;
  started = undefined;
  resetNextAnalytics();
}

/** Options accepted by the build integration. Must be JSON-serializable (no transport). */
export type SlimlyticsAstroOptions = Pick<AstroAnalyticsOptions,
  'writeKey' | 'endpoint' | 'appendWriteKey' | 'consent' | 'disabled' | 'gpcMode'>;

/** The subset of Astro's `astro:config:setup` hook parameters the integration uses. */
export interface AstroSetupParams {
  injectScript(stage: 'page', content: string): void;
  logger?: { warn(message: string): void };
}

export interface SlimlyticsAstroIntegration {
  name: '@slimlytics/tracker/astro';
  hooks: { 'astro:config:setup': (params: AstroSetupParams) => void };
}

// JSON is valid JS (ES2019+). Escape `<` so no value can form `</script>` when inlined.
const serialize = (value: unknown) => JSON.stringify(value).replace(/</g, '\\u003c');

/** Astro integration: `integrations: [slimlytics({ writeKey: env.PUBLIC_SLIMLYTICS_WRITE_KEY })]`. */
export function slimlytics(options: SlimlyticsAstroOptions): SlimlyticsAstroIntegration {
  return {
    name: '@slimlytics/tracker/astro',
    hooks: {
      'astro:config:setup': ({ injectScript, logger }) => {
        const check = validatePublicWriteKey(options.writeKey);
        if (!check.ok && check.reason === 'privateCredential') {
          // Never echo the value: build logs are often public.
          throw new Error(
            `Slimlytics: an API token was configured as ${WRITE_KEY_VARIABLE}. Use the public site write key; keep API tokens on the server.`
          );
        }
        if (options.disabled) return;
        if (!check.ok) {
          logger?.warn(describeWith({
            status: 'misconfigured',
            reason: check.reason,
            endpoint: options.endpoint ?? '/api/collect',
            consent: 'granted',
            pageViews: 0,
            duplicatesSkipped: 0
          }, WRITE_KEY_VARIABLE));
        }
        // Never spread server configuration into a browser bundle.
        const { endpoint, appendWriteKey, consent, gpcMode } = options;
        if ((appendWriteKey !== undefined && typeof appendWriteKey !== 'boolean')
          || ![undefined, true, false, 'granted', 'denied'].includes(consent)
          || ![undefined, 'reduce', 'deny'].includes(gpcMode)) {
          throw new Error('Slimlytics: invalid appendWriteKey, consent or gpcMode setting.');
        }
        if (endpoint !== undefined) {
          const url = URL.parse(endpoint, 'https://example.invalid');
          if (!url || !/^https?:$/.test(url.protocol) || url.username || url.password || url.search || url.hash
            || !/^(?:https?:\/\/|\/(?!\/))/i.test(endpoint)) {
            throw new Error('Slimlytics: use a public HTTP(S) endpoint or root-relative path without credentials, query or fragment.');
          }
        }
        const client = {
          writeKey: check.ok ? options.writeKey : check.reason === 'invalidWriteKey' ? 'invalid' : undefined,
          endpoint, appendWriteKey, consent, gpcMode
        };
        injectScript(
          'page',
          `import { startAstroTracking } from '@slimlytics/tracker/astro';\nstartAstroTracking(${serialize(client)});\n`
        );
      }
    }
  };
}
