import { browser, dev } from '$app/environment';
import { env } from '$env/dynamic/public';
import {
  describeDiagnostics,
  getSvelteKitAnalytics,
  type SvelteKitAnalyticsOptions
} from '@slimlytics/tracker/sveltekit';

// Only PUBLIC_* variables reach the browser. The write key is public by design; API tokens
// belong in server-only private env modules and are refused here if pasted by mistake.
const options = (): SvelteKitAnalyticsOptions => ({
  writeKey: env.PUBLIC_SLIMLYTICS_WRITE_KEY,
  endpoint: env.PUBLIC_SLIMLYTICS_ENDPOINT || '/api/collect',
  appendWriteKey: env.PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY !== 'false',
  // Also disabled during SSR/prerendering: the tracker only runs in the browser.
  disabled: !browser || env.PUBLIC_SLIMLYTICS_DISABLED === 'true',
  // Start denied when a consent banner is required; call setConsent(true) after opt-in.
  consent: env.PUBLIC_SLIMLYTICS_REQUIRE_CONSENT === 'true' ? 'denied' : 'granted'
});

export const analytics = () => getSvelteKitAnalytics(options());
export const track = (name: string, properties?: Record<string, string | number | boolean | null>) =>
  analytics().event(name, properties);
export const setConsent = (granted: boolean) => analytics().consent(granted ? 'granted' : 'denied');
export const logDiagnostics = () => {
  if (dev && browser) console.info(describeDiagnostics(analytics().diagnostics()));
};
