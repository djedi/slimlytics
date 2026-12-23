/**
 * SvelteKit integration: `@slimlytics/tracker/sveltekit`.
 *
 * Reuses the router-driven core from `./nextjs` (one page view per distinct path + query,
 * consent, disabling, duplicate-install and credential diagnostics). SvelteKit apps call
 * `recordNavigation(analytics(), navigation)` from `afterNavigate` in the root layout; it fires
 * once after hydration and after every client-side navigation.
 *
 * No Svelte import is needed: `SvelteKitNavigation` structurally matches `AfterNavigate`.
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
export type SvelteKitAnalytics = NextAnalytics;
export type SvelteKitAnalyticsDiagnostics = NextAnalyticsDiagnostics;
export type SvelteKitAnalyticsStatus = NextAnalyticsStatus;
export type SvelteKitAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

/** The subset of SvelteKit's `AfterNavigate` the integration reads. */
export interface SvelteKitNavigation {
  type?: string;
  to: { url: URL } | null;
}

const WRITE_KEY_VARIABLE = 'PUBLIC_SLIMLYTICS_WRITE_KEY';

/** Page-wide instance; equivalent options across layout remounts return the same object. */
export function getSvelteKitAnalytics(options: SvelteKitAnalyticsOptions): SvelteKitAnalytics {
  return getNextAnalytics({ ...options, writeKeyVariable: WRITE_KEY_VARIABLE });
}

/** Record the navigation destination. Fragments are ignored; repeats are deduplicated. */
export function recordNavigation(analytics: SvelteKitAnalytics, navigation: SvelteKitNavigation): string | undefined {
  const url = navigation.to?.url;
  return url ? analytics.route(url.pathname, url.search) : undefined;
}

export function describeDiagnostics(d: SvelteKitAnalyticsDiagnostics): string {
  return describeWith(d, WRITE_KEY_VARIABLE);
}

/** Destroys the page-wide instance (tests and hot module replacement). */
export const resetSvelteKitAnalytics = resetNextAnalytics;
