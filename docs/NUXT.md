# Nuxt integration

`@slimlytics/tracker/nuxt` runs the cookieless tracker from a client-only Nuxt plugin. It hooks the Nuxt
router (`nuxtApp.$router`), so it records the hydrated first page and each client-side navigation once.
It reuses the router core behind the [Next.js](NEXTJS.md), [SvelteKit](SVELTEKIT.md) and
[Astro](ASTRO.md) integrations, so deduplication, consent, disabling and diagnostics behave the same way.
A minimal runnable example lives in [`tracker/examples/nuxt`](../tracker/examples/nuxt).

## Install

1. In Slimlytics, add the site, then add your Nuxt origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout and install it:

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your Nuxt project
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

4. Declare **public** runtime config in `nuxt.config.ts`:

   ```ts
   export default defineNuxtConfig({
     runtimeConfig: {
       public: {
         slimlytics: { writeKey: '', endpoint: '/api/collect', appendWriteKey: true, requireConsent: false, disabled: false, gpcMode: '' }
       }
     }
   });
   ```

   and set it per environment:

   ```sh
   NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY=<site write key>
   NUXT_PUBLIC_SLIMLYTICS_ENDPOINT=https://analytics.example.com/api/collect
   ```

5. Add `app/plugins/slimlytics.client.ts` (or `plugins/slimlytics.client.ts` in the root layout used by the example):

   ```ts
   import { installNuxtTracking, resolveNuxtOptions } from '@slimlytics/tracker/nuxt';

   export default defineNuxtPlugin(async (nuxtApp) => {
     const analytics = await installNuxtTracking(nuxtApp.$router, resolveNuxtOptions(useRuntimeConfig().public.slimlytics));
     return { provide: { slimlytics: analytics } };
   });
   ```

The `.client` suffix keeps the plugin out of SSR and prerendering. `resolveNuxtOptions` converts
`NUXT_PUBLIC_*` string overrides (`'true'`/`'false'`) to booleans. Other nonempty flags throw rather than silently enabling collection. It also throws on an endpoint that is not a
public HTTP(S) URL or root-relative path, or that contains credentials, query or fragment, and on unknown
`gpcMode` values. For an exact first-party beacon path set `appendWriteKey: false`. Remove any existing
tracker `<script>`. Tested with Nuxt 4.7.1 / vue-router 5.7.6 (the `afterEach(to, from, failure)` API, also
in Nuxt 3); the package itself has no Nuxt or Vue dependency.

## What it records

* **First page:** one page view after `router.isReady()` on every full page load (SSR or SPA).
* **Navigation:** one page view per successful `afterEach` with a distinct path + query. Aborted,
  redirected or guarded navigations (`failure` set), fragment-only changes and repeated loads of the
  same URL are skipped. Calling `installNuxtTracking` again (HMR) installs no second hook.
* **Custom events (optional):** from any component,

  ```ts
  const { $slimlytics } = useNuxtApp();
  const onSignup = () => $slimlytics.event('signup_click', { plan: 'pro' });
  ```

  Outside components, `nuxtAnalytics()` returns the installed instance (or `undefined`).
* Sensitive query parameters are redacted by the core tracker. Form values are never captured.

## Consent and disabling

* `requireConsent: true` (`NUXT_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT=true`) starts without collection; nothing
  is sent until `$slimlytics.consent('granted')`. Granting counts the current page once. Revoking drops
  queued events. The example banner asks on every full load; persist the choice in your app.
* `disabled: true` (`NUXT_PUBLIC_SLIMLYTICS_DISABLED=true`) installs no router hook and sends nothing;
  diagnostics report `disabled`.
* Do Not Track and `#slimlytics-ignore=on` suppress collection. Global Privacy Control defaults to reduced
  collection without titles or custom properties. Set `gpcMode: 'deny'` to suppress it entirely.

## Installation diagnostics

`$slimlytics.diagnostics()` returns local state without network calls, and `describeDiagnostics()` formats
it. The example writes it to `console.debug` in development.

| `status` / `reason` | Meaning |
| --- | --- |
| `misconfigured` / `missingWriteKey` | `NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY` is empty |
| `misconfigured` / `privateCredential` | An API token was supplied; it is refused and never sent or logged |
| `misconfigured` / `invalidWriteKey` | The value is not a site write key UUID |
| `disabled` / `duplicateInstall` | A Slimlytics script tag was found at startup; remove one installation |

Only the last four characters of the key are reported. Then run **Settings → Collection → Installation
check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. Everything under
`runtimeConfig.public` is serialized into the page payload, so never put API tokens there. Keep API
tokens and server ingestion secrets in private `runtimeConfig` keys (top level, not `public`), read only in
`server/` code. The example has no `server/` directory or middleware; any first-party proxy must strip
cookies and `Authorization` headers before forwarding collection requests.

## Platform limits

* Browser only. Nitro server routes, server middleware and SSR requests are not tracked; use
  [server ingestion](SERVER_INGESTION.md) for those.
* Browsers with JavaScript disabled do not send events. Prefetching (`<NuxtLink>`) records nothing.
* Navigation is counted when the router commits, before `<NuxtPage>` transitions finish; `document.title`
  may still be the previous page's for very fast navigations.
* `nuxt generate` / static hosting works; the plugin runs on hydration.
* No Nuxt module (`modules: [...]`) is shipped; the two-file plugin setup avoids a `@nuxt/kit` dependency.
* The installation check reads served HTML, so its `scriptTag` check may not see a bundled plugin.
  Confirm with the `ingestion` check or the Network panel.
* No npm or Nuxt modules-directory publication is part of this change.

## Testing

```sh
cd tracker
npm test -- --run tests/nuxt.test.ts tests/nuxt-example.test.ts
npm run check && npm run build   # emits dist/nuxt.js importing ./nextjs.js
cd ../frontend && npm test -- --run tests/nuxt-docs.test.ts
```
