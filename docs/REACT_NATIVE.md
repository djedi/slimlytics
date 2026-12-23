# React Native integration

`@slimlytics/tracker/react-native` records screens and custom events from iOS and Android apps. It is
JavaScript only: no native module, config plugin or extra dependency, so it works in Expo Go, Expo
development builds and bare React Native. It stores nothing on the device. Deduplication, consent and
credential checks are shared with the [Next.js](NEXTJS.md) and other integrations.
A minimal runnable app lives in [`tracker/examples/react-native`](../tracker/examples/react-native).

## Install

1. In Slimlytics, add a site for the app. Choose an origin you own to represent it, for example
   `https://app.example.com`, and add it to **Settings → Allowed origins**. It does not need to serve a
   website. Use a separate site if you do not want app screens mixed with website pages.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout and install it:

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your app
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

   Metro must resolve package `exports`. If it cannot find `@slimlytics/tracker/react-native`, set
   `resolver.unstable_enablePackageExports = true` in `metro.config.js` or upgrade React Native.
4. Create `analytics.ts`:

   ```ts
   import { AppState, Dimensions, Platform } from 'react-native';
   import { getReactNativeAnalytics } from '@slimlytics/tracker/react-native';

   export const analytics = () => getReactNativeAnalytics({
     writeKey: process.env.EXPO_PUBLIC_SLIMLYTICS_WRITE_KEY,
     endpoint: 'https://analytics.example.com/api/collect',
     appOrigin: 'https://app.example.com',
     consent: 'denied' // until the person agrees; omit if you do not need consent
   }, { AppState, Dimensions, Platform });
   ```

   Bare React Native has no `EXPO_PUBLIC_*` variables; pass the write key as a string.
5. Report screens from your navigator.

   **React Navigation:**

   ```tsx
   const navigationRef = createNavigationContainerRef();
   const onScreen = () => analytics().screen(navigationRef.getCurrentRoute());

   <NavigationContainer ref={navigationRef} onReady={onScreen} onStateChange={onScreen}>
   ```

   **Expo Router**, in the root `_layout.tsx`:

   ```tsx
   const pathname = usePathname();
   const segments = useSegments();
   useEffect(() => {
     analytics().screen({ name: `/${segments.join('/')}`, key: pathname });
   }, [pathname, segments]);
   ```

`getReactNativeAnalytics` returns the same instance for the same options, so it is safe to call anywhere.

| Option | Meaning |
| --- | --- |
| `writeKey` | Public site write key |
| `endpoint` | Absolute HTTPS collector URL. Plain HTTP is accepted only for `localhost`, `127.0.0.1` and private IPv4 addresses |
| `appOrigin` | One of the site's allowed origins, scheme and host only |
| `appendWriteKey` | `false` for an exact first-party beacon path |
| `consent` | `'denied'` to start without collecting; default `'granted'` |
| `disabled` | `true` turns everything off |
| `batchSize`, `batchInterval` | Queue tuning; default 10 events or 5 seconds |

## What it records

* **First screen:** once, when navigation is ready.
* **Navigation:** once per focused screen. Repeated callbacks, re-renders and `setParams` are skipped.
  Going back, or opening the same screen for another item (a new route key), counts again.
* **Address:** `appOrigin` plus the screen name, for example `https://app.example.com/Pricing`. Route
  **parameters and keys are never sent**. Expo Router groups such as `(tabs)` are dropped. Use route
  templates as above, not `pathname`, for the name; as a safety net, segments that look like identifiers
  (numbers, long mixed strings, email addresses) become `:id`.
* **Custom events (optional):** `analytics().event('signup_click', { plan: 'pro' })`, attributed to the
  current screen. Do not put personal data in event names or properties.
* **With each request:** the window width, the tracker version and a user agent such as
  `SlimlyticsReactNative/1.4.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X)`. It has no device model,
  advertising ID or app identifier. The integration sets it because Android's default (`okhttp`) names no
  operating system, so the collector would count those people as automated traffic.

The queue is sent every few seconds and when the app goes to the background.

## Consent and disabling

* `consent: 'denied'` sends no analytics until `analytics().consent('granted')`. Granting counts the current
  screen once. `analytics().consent('denied')` stops collection and drops queued events; a request already
  in progress cannot be recalled.
* The choice lives in memory. Save it in your app (for example with AsyncStorage) and pass it as the initial
  `consent` on the next launch. The example asks on every launch.
* `disabled: true` attaches no listener and makes no request, including the installation check.
* iOS and Android have no Do Not Track or Global Privacy Control signal, so only your consent choice applies.

## Installation diagnostics

`analytics().diagnostics()` returns local state without a request; `describeDiagnostics()` turns it into a
sentence. Mistakes are logged with `console.warn` and never crash the app.

| `reason` | Meaning |
| --- | --- |
| `missingWriteKey`, `invalidWriteKey` | The write key is empty or not a UUID |
| `privateCredential` | An API token was supplied; it is refused and never sent or logged |
| `invalidEndpoint` | The endpoint is relative, not HTTPS, or has credentials, a query or a fragment |
| `invalidAppOrigin` | `appOrigin` is missing or is not just a scheme and host |
| `unsupportedPlatform` | Not iOS or Android |

`lastDelivery` is the result of the latest request: `accepted`, `originRefused`, `unknownWriteKey`,
`rateLimited`, `rejected`, `serverError` or `unreachable`.

`await analytics().checkInstallation()` checks the origin and compares the collector's key fingerprint
with the public write key (a proxy pointing at another site reports `unknownWriteKey`). It
returns `{ ok: true }` or `{ ok: false, reason }` with the values above, `notACollector` (something else
answered at that URL) or `destroyed`. It records no event, but it does contact the server even before
consent, so call it only in development (`__DEV__`).

**Settings → Collection → Installation check** inspects a web page and does not apply to apps. Use
`checkInstallation()`, then confirm that events arrive in Spy.

## Credentials

Anyone can unpack an app bundle, so ship only the write key. Never put API tokens, server write keys or
proxy keys in the app or in `EXPO_PUBLIC_*` variables. `appOrigin` identifies the app to the collector's
allowed-origin rule; it is **not authentication**, since any native client can send the same header. Confirm
purchases and other trusted events from your backend with [server ingestion](SERVER_INGESTION.md).

## Platform limits

* iOS and Android only. For React Native Web use the browser tracker; browsers do not let code set `Origin`.
* The queue is in memory (at most 100 events). Events are lost if the app is killed first or stays offline
  past the first attempt and three retries, and the system may suspend the app during the background flush.
* Returning from the background does not count as a new screen view.
* No titles, referrers, install attribution, deep-link campaigns, crash reports, automatic taps or Web Vitals.
* Visitors are estimated per day from the network address and user agent, as on the web. People on one
  network with the same OS version may be counted as one visitor, and changing networks may count one
  person twice.
* iPads are reported as mobile devices, and the browser is shown as unknown or as the operating system.
* Release builds of iOS and Android block plain HTTP by default, so use an HTTPS collector.
* Declare analytics in your App Store privacy details and Google Play data safety form. This change
  publishes nothing to npm, the App Store or Google Play.

## Testing

```sh
cd tracker
npm test -- --run tests/react-native.test.ts tests/react-native-example.test.ts
npm run check && npm run build   # emits dist/react-native.js
cd ../frontend && npm test -- --run tests/react-native-docs.test.ts
cd .. && cargo test --manifest-path backend/Cargo.toml --test traffic react_native
```

The tests use a runtime with React Native's globals (no DOM, no working `URL`) and run the example's
`analytics.ts` against a local HTTP collector. `npm run verify:react-native` in `tracker/` installs
the example, type-checks it and bundles it for both platforms. Neither runs on a simulator or device.
