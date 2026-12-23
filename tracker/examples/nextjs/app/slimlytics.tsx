'use client';

import { usePathname, useSearchParams } from 'next/navigation';
import { Suspense, useEffect } from 'react';
import { describeDiagnostics, getNextAnalytics, type NextAnalyticsOptions } from '@slimlytics/tracker/nextjs';

// Only NEXT_PUBLIC_* values reach the browser. The write key is public by design; API tokens
// belong in server-only env vars and are refused here if pasted by mistake.
const options: NextAnalyticsOptions = {
  writeKey: process.env.NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY,
  endpoint: process.env.NEXT_PUBLIC_SLIMLYTICS_ENDPOINT ?? '/api/collect',
  appendWriteKey: process.env.NEXT_PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY !== 'false',
  disabled: process.env.NEXT_PUBLIC_SLIMLYTICS_DISABLED === 'true',
  // Start denied when a consent banner is required; call setConsent(true) after opt-in.
  consent: process.env.NEXT_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT === 'true' ? 'denied' : 'granted'
};

export const analytics = () => getNextAnalytics(options);
export const track = (name: string, properties?: Record<string, string | number | boolean | null>) =>
  analytics().event(name, properties);
export const setConsent = (granted: boolean) => analytics().consent(granted ? 'granted' : 'denied');

function RouteTracker() {
  const pathname = usePathname();
  const search = useSearchParams()?.toString();
  useEffect(() => {
    if (pathname == null || search == null) return;
    const instance = analytics();
    instance.route(pathname, search);
    if (process.env.NODE_ENV !== 'production') console.info(describeDiagnostics(instance.diagnostics()));
  }, [pathname, search]);
  return null;
}

/** Render once in the root layout. */
export function SlimlyticsAnalytics() {
  // useSearchParams needs a Suspense boundary so static pages are not forced to render dynamically.
  return (
    <Suspense fallback={null}>
      <RouteTracker />
    </Suspense>
  );
}
