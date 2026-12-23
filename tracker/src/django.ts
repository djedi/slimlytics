/**
 * Browser half of the Django integration (`tracker/django`).
 *
 * Django projects usually have no JavaScript bundler, so this is not a package entry point: it is
 * built into one self-contained static file that the `{% slimlytics %}` template tag loads after
 * rendering public settings as `<meta name="slimlytics-*">` tags. Full page loads each record a
 * first page; htmx (`hx-boost`, `hx-push-url`) and Turbo navigations are recorded once each. The
 * router core in `./nextjs` provides deduplication, consent, disabling and diagnostics.
 */
import {
  describeDiagnostics,
  getNextAnalytics,
  resetNextAnalytics,
  type NextAnalytics,
  type NextAnalyticsOptions
} from './nextjs';
import { readLaravelConfig, resolveLaravelOptions } from './laravel';

export type DjangoAnalyticsOptions = Omit<NextAnalyticsOptions, 'writeKeyVariable'>;

/** `window.slimlytics`: the page API for templates and static scripts (shared with `./wordpress`). */
export interface PageBrowserApi extends Pick<NextAnalytics, 'event' | 'consent' | 'diagnostics'> {
  /** One-line installation status for the browser console. */
  status(): string;
}
export type DjangoBrowserApi = PageBrowserApi;

const WRITE_KEY_SETTING = "SLIMLYTICS['WRITE_KEY']";
/**
 * Each fires after the URL has changed. `htmx:replacedInHistory` is deliberately absent:
 * `hx-replace-url` refines the current screen (live search, filters) rather than opening a page.
 */
const NAVIGATION_EVENTS = ['htmx:pushedIntoHistory', 'htmx:historyRestore', 'turbo:load'] as const;

let stopListening: (() => void) | undefined;

/** Record the current page and later htmx/Turbo navigations. Safe to call repeatedly. */
export function startDjangoTracking(options: DjangoAnalyticsOptions): NextAnalytics {
  const analytics = getNextAnalytics({ ...options, writeKeyVariable: WRITE_KEY_SETTING });
  stopListening?.();
  stopListening = undefined;
  if (analytics.diagnostics().status !== 'active') return analytics;
  const record = () => analytics.route(location.pathname, location.search);
  for (const name of NAVIGATION_EVENTS) document.addEventListener(name, record);
  stopListening = () => {
    for (const name of NAVIGATION_EVENTS) document.removeEventListener(name, record);
  };
  // Every classic Django navigation is a new document: do not leave its page view to the batch timer.
  if (record()) void analytics.flush();
  return analytics;
}

type SlimlyticsWindow = { slimlytics?: PageBrowserApi };

/**
 * Start from the rendered `<meta name="slimlytics-*">` settings and expose `window.slimlytics`.
 * `writeKeySetting` names the server-side setting in diagnostics.
 */
export function installFromPage(
  start: (options: DjangoAnalyticsOptions) => NextAnalytics = startDjangoTracking,
  writeKeySetting = WRITE_KEY_SETTING
): void {
  const page = window as unknown as SlimlyticsWindow;
  // A classic script included twice runs twice. An element with id="slimlytics" is not an install.
  if (typeof page.slimlytics?.diagnostics === 'function') return;
  try {
    const analytics = start(resolveLaravelOptions(readLaravelConfig(document)));
    page.slimlytics = {
      event: analytics.event,
      consent: analytics.consent,
      diagnostics: analytics.diagnostics,
      status: () => describeDiagnostics(analytics.diagnostics(), writeKeySetting)
    };
  } catch (error) {
    // Configuration messages never contain the rejected value.
    console.warn(error instanceof Error ? error.message : 'Slimlytics: could not start.');
  }
}

/** Removes the page-wide instance, listeners and API (tests). */
export function resetDjangoTracking(): void {
  stopListening?.();
  stopListening = undefined;
  delete (window as unknown as SlimlyticsWindow).slimlytics;
  resetNextAnalytics();
}
