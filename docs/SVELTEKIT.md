# SvelteKit integration

`@slimlytics/tracker/sveltekit` connects the cookieless tracker to SvelteKit's `afterNavigate`
lifecycle. It reuses the router core behind the [Next.js integration](NEXTJS.md), so deduplication,
consent, disabling and diagnostics work the same way. A minimal runnable example lives in
[`tracker/examples/sveltekit`](../tracker/examples/sveltekit).

## Install

1. In Slimlytics, add the site, then add your SvelteKit origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout and install it:

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your SvelteKit app
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

   ```sh
   # .env
   PUBLIC_SLIMLYTICS_WRITE_KEY=<site write key>
   PUBLIC_SLIMLYTICS_ENDPOINT=https://analytics.example.com/api/collect
   ```

4. Copy [`src/lib/slimlytics.ts`](../tracker/examples/sveltekit/src/lib/slimlytics.ts) into your app and
   register the navigation hook once in the root layout:

   ```svelte
   <!-- src/routes/+layout.svelte -->
   <script lang="ts">
     import { afterNavigate } from '$app/navigation';
     import { recordNavigation } from '@slimlytics/tracker/sveltekit';
     import { analytics } from '$lib/slimlytics';

     let { children } = $props();
     afterNavigate((navigation) => recordNavigation(analytics(), navigation));
   </script>

   {@render children()}
   ```

Remove any existing tracker `<script>` from `app.html` before installing. The example reads
`$env/dynamic/public`, so an unset variable reports `missingWriteKey` instead of failing the build.
Use `$env/static/public` if you prefer build-time values. For an exact first-party beacon path set
`PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY=false` and use that path as the endpoint.

## What it records

* **First screen:** `afterNavigate` runs once after hydration (`type: 'enter'`), recording one page view.
* **Navigation:** one page view per distinct path + query. Fragment-only changes, repeated callbacks
  (layout remounts, `invalidate`, `goto` to the same URL) and `to: null` navigations are skipped.
  Only SvelteKit drives page views (`autoTrack: false`).
* **Custom events (optional):** `track('signup_click', { plan: 'pro' })` from the example, or
  `analytics().event(...)`.
* Sensitive query parameters are redacted by the core tracker. Form values are never captured.

## Consent and disabling

* `PUBLIC_SLIMLYTICS_REQUIRE_CONSENT=true` starts with `consent: 'denied'`; nothing is sent until
  `setConsent(true)`. Granting counts the current screen once. Revoking drops queued events. The example
  banner asks on every load; persist the choice in your app.
* `PUBLIC_SLIMLYTICS_DISABLED=true` creates no tracker and sends nothing. The example also passes
  `disabled: !browser`, so SSR and prerendering never collect.
* Do Not Track and `#slimlytics-ignore=on` suppress collection. Global Privacy Control defaults to
  reduced collection without titles or custom properties. Set `gpcMode: 'deny'` in the options to
  suppress collection entirely for GPC visitors.

## Installation diagnostics

`analytics().diagnostics()` returns local state without network calls; `describeDiagnostics()` from
`@slimlytics/tracker/sveltekit` formats it with SvelteKit variable names. The example logs it in `dev`.

| `status` / `reason` | Meaning |
| --- | --- |
| `misconfigured` / `missingWriteKey` | `PUBLIC_SLIMLYTICS_WRITE_KEY` is empty |
| `misconfigured` / `privateCredential` | An API token (`slyt_`, `slrt_`) was supplied; it is refused and never sent or logged |
| `misconfigured` / `invalidWriteKey` | The value is not a site write key UUID |
| `disabled` / `disabled` | Disabled by configuration or not running in a browser |
| `disabled` / `duplicateInstall` | A Slimlytics script tag was found at startup; remove one installation |

Only the last four characters of the key are reported. Then run **Settings → Collection → Installation
check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. SvelteKit sends every `PUBLIC_*`
variable to the browser, so never put API tokens or server ingestion secrets there. Keep them in
`$env/static/private` or `$env/dynamic/private`, which SvelteKit refuses to import into client code.
The example has no `hooks.server.ts` and no proxy; any first-party proxy must strip cookies and
`Authorization` headers before forwarding collection requests.

## Platform limits

* Browser only. Server `load` functions, form actions, `+server.ts` endpoints and hooks are not tracked;
  use [server ingestion](SERVER_INGESTION.md) for those.
* With `csr = false` on a page there is no client router, so `afterNavigate` never runs and that page
  is not counted. Use the script tag for fully server-rendered pages.
* `data-sveltekit-preload-data` and `preloadData` do not record page views; only completed navigations do.
* `$env/static/public` values are inlined at build time. The static example also snapshots dynamic
  public variables in `_app/env.js`; rebuild after changes. Serve `200.html` as the SPA fallback.
* The installation check reads served HTML, so its `scriptTag` check may not see a bundled integration.
  Confirm with the `ingestion` check or the Network panel.
* No npm/marketplace publication is part of this change.

## Testing

```sh
cd tracker
npm test -- --run tests/sveltekit.test.ts tests/sveltekit-example.test.ts
npm run check && npm run build   # emits dist/sveltekit.js importing ./nextjs.js
cd ../frontend && npm test -- --run tests/sveltekit-docs.test.ts
```
