import { AppState, Dimensions, Platform } from 'react-native';
import {
  describeDiagnostics,
  getReactNativeAnalytics,
  type ReactNativeAnalyticsOptions,
  type ReactNativeRoute
} from '@slimlytics/tracker/react-native';

// EXPO_PUBLIC_* values are compiled into the app and can be read by anyone who downloads it.
// The write key is public by design; API tokens are refused here if pasted by mistake.
const options: ReactNativeAnalyticsOptions = {
  writeKey: process.env.EXPO_PUBLIC_SLIMLYTICS_WRITE_KEY,
  endpoint: process.env.EXPO_PUBLIC_SLIMLYTICS_ENDPOINT,
  appOrigin: process.env.EXPO_PUBLIC_SLIMLYTICS_APP_ORIGIN,
  // Privacy-safe parsing: only an explicit "false" skips the consent prompt or keeps collection on.
  consent: process.env.EXPO_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT === 'false' ? 'granted' : 'denied',
  disabled: !['', 'false'].includes(process.env.EXPO_PUBLIC_SLIMLYTICS_DISABLED ?? '')
};

export const analytics = () => getReactNativeAnalytics(options, { AppState, Dimensions, Platform });
export const trackScreen = (route: ReactNativeRoute | undefined) => { analytics().screen(route); };
export const track = (name: string, properties?: Record<string, string | number | boolean | null>) => {
  analytics().event(name, properties);
};
export const setConsent = (granted: boolean) => analytics().consent(granted ? 'granted' : 'denied');

/** Development aid: asks the collector whether it accepts this key and origin. */
export async function reportInstallation(): Promise<string> {
  const check = await analytics().checkInstallation();
  return `${describeDiagnostics(analytics().diagnostics())} — ${check.ok ? 'the collector accepts this app' : `check failed: ${check.reason}`}`;
}
