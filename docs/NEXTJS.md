# Next.js integration

`@slimlytics/tracker/nextjs` connects the cookieless tracker to the Next.js router. It works with the
App Router (`usePathname` + `useSearchParams`) and the Pages Router (`router.events`). A runnable
example lives in [`tracker/examples/nextjs`](../tracker/examples/nextjs).

## Install

1. In Slimlytics, add the site, then add your Next.js origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout, then install it and set public env vars. Use TypeScript `moduleResolution: "bundler"` for subpath types.

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your Next.js app
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

   ```sh
   # .env.local
   NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY=<site write key>
   NEXT_PUBLIC_SLIMLYTICS_ENDPOINT=https://analytics.example.com/api/collect
   ```

4. Copy [`app/slimlytics.tsx`](../tracker/examples/nextjs/app/slimlytics.tsx) into your app and render
   `<SlimlyticsAnalytics />` once in `app/layout.tsx`.

Remove any existing tracker snippet before installing. For an exact first-party beacon path set
`NEXT_PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY=false` and use that path as the endpoint. Leave the default
for `/api/collect` prefixes. This example does not create a proxy.

The component is a client component wrapped in `<Suspense>`, so `useSearchParams` does not force
static routes to render dynamically. In projects with both `app/` and `pages/`, the component waits
until both navigation hooks are ready. An empty query still counts as a ready route.

### Pages Router

```ts
// pages/_app.tsx
// Inside App, using useRouter() from next/router and getNextAnalytics from @slimlytics/tracker/nextjs
const router = useRouter();
useEffect(() => {
  if (!router.isReady) return;
  const analytics = getNextAnalytics({ writeKey: process.env.NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY,
    appendWriteKey: process.env.NEXT_PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY !== 'false',
    endpoint: process.env.NEXT_PUBLIC_SLIMLYTICS_ENDPOINT });
  const record = (url: string) => { const u = new URL(url, location.href); analytics.route(u.pathname, u.search); };
  record(router.asPath);
  router.events.on('routeChangeComplete', record);
  return () => router.events.off('routeChangeComplete', record);
}, [router]);
```

## What it records

* **First screen:** one page view after hydration.
* **Navigation:** one page view per distinct path + query. Fragments are ignored. StrictMode double
  effects, re-renders, remounts and Next's scroll-restoration `replaceState` do not create duplicates.
  Only the router drives page views (`autoTrack: false`). The active adapter wraps `history.pushState`
  and `history.replaceState` solely to process opt-out toggles on hash-only navigations.
* **Custom events (optional):** `analytics().event('signup_click', { plan: 'pro' })`, or `track()`
  from the example.
* Sensitive query parameters are redacted by the core tracker before sending.

## Consent and disabling

* Set `consent: 'denied'` (example: `NEXT_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT=true`) to send nothing
  until `consent('granted')`. Granting counts the current screen once. Revoking drops queued events.
  Your app must store the visitor's choice; the minimal example banner asks on every load.
* `disabled: true` (example: `NEXT_PUBLIC_SLIMLYTICS_DISABLED=true`, or `NODE_ENV !== 'production'`)
  creates no tracker and sends nothing.
* Changing batching or interaction settings preserves pending events and route deduplication while
  both trackers allow collection with the same write key, resolved endpoint and transport. Keep custom
  transports stable. An in-flight batch retains its retry budget across compatible changes. Changing
  destinations, switching transports or disabling discards pending events. Opting out clears queued
  views; after resuming, the next router notification can count a discarded screen again.
* Do Not Track, Global Privacy Control (`gpcMode`) and the visitor opt-out (`#slimlytics-ignore=on`)
  apply as with the script tag.

## Installation diagnostics

`analytics().diagnostics()` returns local state without network calls:

```json
{ "status": "active", "writeKeySuffix": "3f9a", "endpoint": "/api/collect",
  "consent": "granted", "pageViews": 3, "duplicatesSkipped": 2, "lastRoute": "/pricing" }
```

| `status` / `reason` | Meaning |
| --- | --- |
| `misconfigured` / `missingWriteKey` | `NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY` is empty at build time |
| `misconfigured` / `privateCredential` | An API token (`slyt_`, `slrt_`) was supplied; it is refused and never sent |
| `misconfigured` / `invalidWriteKey` | The value is not a site write key UUID |
| `disabled` / `disabled` | Disabled by configuration |
| `disabled` / `duplicateInstall` | Found a `data-write-key` tag or a same-origin async script matching the generated `/012345abcdef.js` format at startup. This heuristic can match unrelated assets and misses custom paths or later insertions. |

Problems other than deliberate disabling are logged once with `console.warn`; the example logs
diagnostics with `console.info` in development. Only the last four characters of the key are reported.
Then run **Settings → Collection → Installation check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).
It detects Next.js as an SPA, CSP and origin problems.

## Credentials

The write key is public: it only accepts events for allowed origins. Never put API tokens or server
ingestion secrets in `NEXT_PUBLIC_*` variables, because Next.js inlines those into client bundles.
Use the collector URL directly. Avoid external Next.js rewrites: they can forward application cookies
and Authorization headers. Any first-party proxy must strip both before forwarding collection requests.

## Platform limits

* The adapter requires a browser. On the server it reports `serverRender` and does nothing. Server
  components, route handlers and middleware are not tracked. Use [server ingestion](SERVER_INGESTION.md) for crawlers.
* `NEXT_PUBLIC_*` values are inlined at build time. Rebuild after changing them.
* Static exports (`output: 'export'`) need a separate collector URL or proxy.
* Prefetching does not record page views; only rendered routes do.
* The installation check reads served HTML, and the npm integration is bundled JavaScript. So the
  `scriptTag` check may not see it. Confirm collection with the `ingestion` check or the Network panel.
* No npm/marketplace publication is part of this change. The package subpath is ready for the existing release process.

## Testing

```sh
cd tracker
npm test -- --run tests/nextjs.test.ts tests/nextjs-example.test.ts
npm run check && npm run build   # emits dist/nextjs.js importing ./slimlytics.es.js
```
