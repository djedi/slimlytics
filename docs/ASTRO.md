# Astro integration

`@slimlytics/tracker/astro` is an Astro integration. It injects one bundled page script that runs the
cookieless tracker, and works with or without `<ClientRouter />` view transitions. It reuses the router
core behind the [Next.js](NEXTJS.md) and [SvelteKit](SVELTEKIT.md) integrations, so deduplication,
consent, disabling and diagnostics behave the same way. A minimal runnable example lives in
[`tracker/examples/astro`](../tracker/examples/astro).

## Install

1. In Slimlytics, add the site, then add your Astro origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout and install it:

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your Astro project
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

   ```sh
   # .env
   PUBLIC_SLIMLYTICS_WRITE_KEY=<site write key>
   PUBLIC_SLIMLYTICS_ENDPOINT=https://analytics.example.com/api/collect
   ```

4. Register the integration in `astro.config.mjs`:

   ```js
   import { defineConfig } from 'astro/config';
   import { loadEnv } from 'vite';
   import { slimlytics } from '@slimlytics/tracker/astro';

   const env = loadEnv(process.argv.includes('dev') ? 'development' : 'production', process.cwd(), 'PUBLIC_');

   export default defineConfig({
     integrations: [
       slimlytics({
         writeKey: env.PUBLIC_SLIMLYTICS_WRITE_KEY,
         endpoint: env.PUBLIC_SLIMLYTICS_ENDPOINT || '/api/collect'
       })
     ]
   });
   ```

Tested with Astro 5.18.2 and Node 26 (use Node 22.13+ for `URL.parse`). Declare the matching Vite version
as a dev dependency if importing `loadEnv` (Vite 6 for this example). Remove any existing tracker `<script>`.
The build accepts only `writeKey`, `endpoint`, `appendWriteKey`, `consent`, `disabled` and `gpcMode`.
Use a public HTTP(S) URL or root-relative path without credentials, query or fragment. For an exact
first-party beacon path pass `appendWriteKey: false` and use that path as the endpoint.

## What it records

* **First page:** the injected script records one page view on every full page load.
* **Navigation:** with `<ClientRouter />`, one page view per `astro:page-load` with a distinct path + query.
  The `astro:page-load` that Astro also fires on the first page, fragment-only changes and repeated loads
  of the same URL are skipped. Without view transitions every navigation is a full load and is counted once.
* **Custom events (optional):** from any client script,

  ```ts
  import { astroAnalytics } from '@slimlytics/tracker/astro';
  astroAnalytics()?.event('signup_click', { plan: 'pro' });
  ```

  The example sends events from elements with `data-slimlytics-event`.
* Sensitive query parameters are redacted by the core tracker. Form values are never captured.

## Consent and disabling

* `consent: 'denied'` starts without collection; nothing is sent until `astroAnalytics()?.consent('granted')`.
  Granting counts the current page once. Revoking drops queued events. The example banner
  (`PUBLIC_SLIMLYTICS_REQUIRE_CONSENT=true`) asks on every full load; persist the choice in your app and
  pass it on each load.
* `disabled: true` (`PUBLIC_SLIMLYTICS_DISABLED=true` in the example) injects no script at all; `astroAnalytics()`
  returns `undefined`.
* Do Not Track and `#slimlytics-ignore=on` suppress collection. Global Privacy Control defaults to reduced
  collection without titles or custom properties. Pass `gpcMode: 'deny'` to suppress it entirely.

## Installation diagnostics

At build time the integration:

* **fails the build** if an API token (`slyt_`, `slrt_`, `sk_`, `rk_` prefixes) is configured. The error
  never prints the value.
* logs a warning naming `PUBLIC_SLIMLYTICS_WRITE_KEY` when the key is missing or not a UUID.

In the browser `astroAnalytics()?.diagnostics()` returns local state without network calls, and
`describeDiagnostics()` formats it. The example writes it to `console.debug`.

| `status` / `reason` | Meaning |
| --- | --- |
| `misconfigured` / `missingWriteKey` | `PUBLIC_SLIMLYTICS_WRITE_KEY` is empty |
| `misconfigured` / `privateCredential` | An API token was supplied; it is refused and never sent or logged |
| `misconfigured` / `invalidWriteKey` | The value is not a site write key UUID |
| `disabled` / `duplicateInstall` | A Slimlytics script tag was found at startup; remove one installation |

Only the last four characters of the key are reported. Then run **Settings → Collection → Installation
check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. Everything passed to `slimlytics()`
ships to browsers, so load only `PUBLIC_*` variables (the example calls `loadEnv` with the `PUBLIC_` prefix).
Keep API tokens and server ingestion secrets in `astro:env/server` or non-public env variables, used only
in server code. The example has no middleware or endpoints; any first-party proxy must strip cookies and
`Authorization` headers before forwarding collection requests.

## Platform limits

* Browser only. Server endpoints, middleware, actions and on-demand SSR requests are not tracked; use
  [server ingestion](SERVER_INGESTION.md) for those.
* Even otherwise script-free pages receive the injected page script. Browsers with JavaScript disabled
  do not send events.
* `transition:persist` islands and `astro:after-swap` do not record page views; only `astro:page-load` does.
  Prefetching does not record page views.
* Options are fixed at build time. Changing the key requires a rebuild; per-request configuration is not supported.
* The installation check reads served HTML, so its `scriptTag` check may not see a bundled integration.
  Confirm with the `ingestion` check or the Network panel.
* No npm or Astro integrations-directory publication is part of this change.

## Testing

```sh
cd tracker
npm test -- --run tests/astro.test.ts tests/astro-example.test.ts
npm run check && npm run build   # emits dist/astro.js importing ./nextjs.js
cd ../frontend && npm test -- --run tests/astro-docs.test.ts
```
