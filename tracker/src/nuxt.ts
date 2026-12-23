/**
 * Nuxt integration: `@slimlytics/tracker/nuxt`.
 *
 * No Nuxt or Vue import. Apps add a client-only plugin (`plugins/slimlytics.client.ts`):
 *
 *   export default defineNuxtPlugin((nuxtApp) =>
 *     installNuxtTracking(nuxtApp.$router, resolveNuxtOptions(useRuntimeConfig().public.slimlytics)));
 *
 * `installNuxtTracking` records the hydrated route once the router is ready and every successful
 * `router.afterEach` navigation. It reuses the router core from `./nextjs` (deduplication by
 * path + query, consent, disabling, duplicate-install and credential diagnostics).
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
export type NuxtAnalytics = NextAnalytics;
export type NuxtAnalyticsDiagnostics = NextAnalyticsDiagnostics;
export type NuxtAnalyticsStatus = NextAnalyticsStatus;
export type NuxtAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

/** The subset of a vue-router route the integration reads. */
export interface NuxtRouteLike {
  path: string;
  fullPath: string;
}

/** The subset of vue-router's `Router` (`nuxtApp.$router`) the integration uses. */
export interface NuxtRouterLike {
  currentRoute: { value: NuxtRouteLike };
  isReady(): Promise<unknown>;
  afterEach(guard: (to: NuxtRouteLike, from: NuxtRouteLike, failure?: unknown) => unknown): () => void;
}

const WRITE_KEY_VARIABLE = 'NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY';

let started: NuxtAnalytics | undefined;
let stopListening: (() => void) | undefined;

/** Page-wide instance; equivalent options return the same object. */
export function getNuxtAnalytics(options: NuxtAnalyticsOptions): NuxtAnalytics {
  return getNextAnalytics({ ...options, writeKeyVariable: WRITE_KEY_VARIABLE });
}

/** The instance installed by the plugin, for components (custom events, consent banners). */
export function nuxtAnalytics(): NuxtAnalytics | undefined {
  return started;
}

/** Record a route. Fragments are ignored; repeats are deduplicated. */
export function recordRoute(analytics: NuxtAnalytics, route: NuxtRouteLike): string | undefined {
  const query = route.fullPath.split('#')[0].indexOf('?');
  const search = query < 0 ? '' : route.fullPath.split('#')[0].slice(query);
  return analytics.route(route.path, search);
}

/**
 * Install tracking on the Nuxt router. Records the current route after hydration and each
 * successful navigation; aborted or redirected navigations (`failure`) are skipped. Disabled
 * configurations install no hook. Safe to call repeatedly; only one hook is installed.
 */
export async function installNuxtTracking(router: NuxtRouterLike, options: NuxtAnalyticsOptions): Promise<NuxtAnalytics> {
  const analytics = getNuxtAnalytics(options);
  if (typeof document === 'undefined') return analytics;
  stopListening?.();
  stopListening = undefined;
  started = analytics;
  if (analytics.diagnostics().status !== 'active') return analytics;
  const remove = router.afterEach((to, _from, failure) => {
    if (!failure) recordRoute(analytics, to);
  });
  stopListening = remove;
  await router.isReady();
  if (stopListening === remove) recordRoute(analytics, router.currentRoute.value);
  return analytics;
}

export function describeDiagnostics(d: NuxtAnalyticsDiagnostics): string {
  return describeWith(d, WRITE_KEY_VARIABLE);
}

/** Destroys the page-wide instance and router hook (tests and hot module replacement). */
export function resetNuxtAnalytics(): void {
  stopListening?.();
  stopListening = undefined;
  started = undefined;
  resetNextAnalytics();
}

/** Shape of `runtimeConfig.public.slimlytics`; `NUXT_PUBLIC_SLIMLYTICS_*` env overrides arrive as strings. */
export interface NuxtPublicSlimlyticsConfig {
  writeKey?: string;
  endpoint?: string;
  appendWriteKey?: boolean | string;
  requireConsent?: boolean | string;
  disabled?: boolean | string;
  gpcMode?: string;
}

function flag(value: boolean | string | undefined, fallback: boolean): boolean {
  if (value === undefined || value === '') return fallback;
  if (value === true || value === 'true') return true;
  if (value === false || value === 'false') return false;
  throw new Error('Slimlytics: configuration flags must be true or false.');
}

/** Turn public runtime config into tracker options, rejecting unsafe endpoints. */
export function resolveNuxtOptions(config: NuxtPublicSlimlyticsConfig | undefined): NuxtAnalyticsOptions {
  const c = config ?? {};
  const endpoint = c.endpoint || '/api/collect';
  let url: URL | undefined;
  try { url = new URL(endpoint, 'https://example.invalid'); } catch { /* Reject below without logging input. */ }
  if (!url || !/^https?:$/.test(url.protocol) || url.username || url.password || /[\\?#\s]/.test(endpoint)
    || !/^(?:https?:\/\/|\/(?!\/))/i.test(endpoint)) {
    throw new Error('Slimlytics: use a public HTTP(S) endpoint or root-relative path without credentials, query or fragment.');
  }
  const gpcMode = c.gpcMode || undefined;
  if (gpcMode !== undefined && gpcMode !== 'reduce' && gpcMode !== 'deny') {
    throw new Error("Slimlytics: gpcMode must be 'reduce' or 'deny'.");
  }
  return {
    writeKey: c.writeKey || undefined,
    endpoint,
    appendWriteKey: flag(c.appendWriteKey, true),
    consent: flag(c.requireConsent, false) ? 'denied' : 'granted',
    disabled: flag(c.disabled, false),
    gpcMode
  };
}
