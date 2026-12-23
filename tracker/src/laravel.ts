/**
 * Laravel integration: `@slimlytics/tracker/laravel`.
 *
 * No Laravel, Livewire, Inertia or Turbo import. The server side is a Blade partial that renders
 * public settings from `config('services.slimlytics.*')` as `<meta name="slimlytics-*">` tags; the
 * Vite entry (`resources/js/app.js`) then calls:
 *
 *   startLaravelTracking(resolveLaravelOptions(readLaravelConfig(document)));
 *
 * It records the first page and every SPA-style navigation from Livewire `wire:navigate`
 * (`livewire:navigated`), Inertia (`inertia:navigate`) and Hotwire Turbo (`turbo:load`). Classic
 * full-page Blade navigation is just a new first page. It reuses the router core from `./nextjs`
 * (deduplication by path + query, consent, disabling, duplicate-install and credential diagnostics).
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
import { resolveNuxtOptions } from './nuxt';

export { validatePublicWriteKey };
export type LaravelAnalytics = NextAnalytics;
export type LaravelAnalyticsDiagnostics = NextAnalyticsDiagnostics;
export type LaravelAnalyticsStatus = NextAnalyticsStatus;
export type LaravelAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

const WRITE_KEY_VARIABLE = 'SLIMLYTICS_WRITE_KEY';
/** Navigation events from Livewire 3+, Inertia and Turbo. Each fires after the URL has changed. */
export const LARAVEL_NAVIGATION_EVENTS = ['livewire:navigated', 'inertia:navigate', 'turbo:load'] as const;

let started: LaravelAnalytics | undefined;
let stopListening: (() => void) | undefined;

/** Page-wide instance; equivalent options return the same object. */
export function getLaravelAnalytics(options: LaravelAnalyticsOptions): LaravelAnalytics {
  return getNextAnalytics({ ...options, writeKeyVariable: WRITE_KEY_VARIABLE });
}

/** The instance started from `app.js`, for page scripts (custom events, consent banners). */
export function laravelAnalytics(): LaravelAnalytics | undefined {
  return started;
}

/** Record the current page (fragments ignored, repeats deduplicated). */
export function recordPage(analytics: LaravelAnalytics): string | undefined {
  return typeof location === 'undefined' ? undefined : analytics.route(location.pathname, location.search);
}

/**
 * Start tracking: records the current page and listens for Livewire/Inertia/Turbo navigations.
 * Disabled or misconfigured setups install no listeners. Safe to call repeatedly.
 */
export function startLaravelTracking(options: LaravelAnalyticsOptions): LaravelAnalytics {
  const analytics = getLaravelAnalytics(options);
  if (typeof document === 'undefined') return analytics;
  stopListening?.();
  stopListening = undefined;
  started = analytics;
  if (analytics.diagnostics().status !== 'active') return analytics;
  const onNavigate = () => { if (started) recordPage(started); };
  for (const name of LARAVEL_NAVIGATION_EVENTS) document.addEventListener(name, onNavigate);
  stopListening = () => {
    for (const name of LARAVEL_NAVIGATION_EVENTS) document.removeEventListener(name, onNavigate);
  };
  recordPage(analytics);
  return analytics;
}

export function describeDiagnostics(d: LaravelAnalyticsDiagnostics): string {
  return describeWith(d, WRITE_KEY_VARIABLE);
}

/** Destroys the page-wide instance and listeners (tests and Vite hot module replacement). */
export function resetLaravelAnalytics(): void {
  stopListening?.();
  stopListening = undefined;
  started = undefined;
  resetNextAnalytics();
}

/** Settings rendered by the Blade partial (`resources/views/partials/slimlytics.blade.php`). */
export interface LaravelSlimlyticsConfig {
  writeKey?: string;
  endpoint?: string;
  appendWriteKey?: string;
  requireConsent?: string;
  disabled?: string;
  gpcMode?: string;
}

const META: Record<keyof LaravelSlimlyticsConfig, string> = {
  writeKey: 'slimlytics-write-key',
  endpoint: 'slimlytics-endpoint',
  appendWriteKey: 'slimlytics-append-write-key',
  requireConsent: 'slimlytics-require-consent',
  disabled: 'slimlytics-disabled',
  gpcMode: 'slimlytics-gpc-mode'
};

/** Read `<meta name="slimlytics-*">` tags; absent tags are omitted. */
export function readLaravelConfig(doc: Pick<Document, 'querySelector'>): LaravelSlimlyticsConfig {
  const config: LaravelSlimlyticsConfig = {};
  for (const [key, name] of Object.entries(META) as Array<[keyof LaravelSlimlyticsConfig, string]>) {
    const value = doc.querySelector<HTMLMetaElement>(`meta[name="${name}"]`)?.content;
    if (value !== undefined) config[key] = value.trim();
  }
  return config;
}

/** Turn Blade-rendered settings into tracker options, rejecting unsafe endpoints and ambiguous flags. */
export function resolveLaravelOptions(config: LaravelSlimlyticsConfig | undefined): LaravelAnalyticsOptions {
  return resolveNuxtOptions(config);
}
