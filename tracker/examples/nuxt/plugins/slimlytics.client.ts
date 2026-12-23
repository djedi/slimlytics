import {
  describeDiagnostics,
  installNuxtTracking,
  resolveNuxtOptions
} from '@slimlytics/tracker/nuxt';

// `.client.ts`: runs only in the browser, never during SSR or prerendering.
// Only runtimeConfig.public reaches browsers; the write key is public by design.
export default defineNuxtPlugin(async (nuxtApp) => {
  const analytics = await installNuxtTracking(nuxtApp.$router, resolveNuxtOptions(useRuntimeConfig().public.slimlytics));
  // Installation diagnostics (local only, no network): visible with the console's verbose level.
  if (import.meta.dev) console.debug(describeDiagnostics(analytics.diagnostics()));
  return { provide: { slimlytics: analytics } };
});
