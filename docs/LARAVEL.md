# Laravel integration

`@slimlytics/tracker/laravel` runs the cookieless tracker from a Laravel app's Vite entry. Public settings
live in `config/services.php` and reach the browser through a small Blade partial of `<meta>` tags, so they
can change per environment without rebuilding assets. It records every full page load and, when the app
uses Livewire `wire:navigate`, Inertia or Hotwire Turbo, every client-side navigation once. It reuses the
router core behind the [Next.js](NEXTJS.md), [SvelteKit](SVELTEKIT.md), [Astro](ASTRO.md) and
[Nuxt](NUXT.md) integrations, so deduplication, consent, disabling and diagnostics behave the same way.
A minimal runnable example lives in [`tracker/examples/laravel`](../tracker/examples/laravel).

## Install

1. In Slimlytics, add the site, then add your Laravel origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased package from this checkout and install it in your Laravel project:

   ```sh
   # From the tracker directory
   npm ci && npm run build && npm pack
   # From your Laravel project
   npm install /path/to/tracker/slimlytics-tracker-1.4.0.tgz
   ```

4. Merge [the example services config](../tracker/examples/laravel/config/services.php) into
   `config/services.php`: copy the validation before `return` and the `slimlytics` entry inside the array.
   PHP blanks non-UUID keys before rendering (reported as `missingWriteKey`) and disables tracking for
   credential-bearing URLs. The `privateCredential` and `invalidWriteKey` diagnostics below apply to
   direct JavaScript configuration. Add the public settings to `.env`:

   ```sh
   SLIMLYTICS_WRITE_KEY=<site write key>
   SLIMLYTICS_ENDPOINT=https://analytics.example.com/api/collect
   ```

   Laravel's `env()` casts `true`/`false` strings; run `php artisan config:clear` after changes if config is cached.

5. Copy `resources/views/partials/slimlytics.blade.php` from the example and include it in your layout
   `<head>` **before** `@vite`:

   ```blade
   @include('partials.slimlytics')
   @vite(['resources/js/app.js'])
   ```

6. In `resources/js/app.js`:

   ```js
   import { readLaravelConfig, resolveLaravelOptions, startLaravelTracking } from '@slimlytics/tracker/laravel';

   const analytics = startLaravelTracking(resolveLaravelOptions(readLaravelConfig(document)));
   ```

`resolveLaravelOptions` accepts only `true`/`false` for flags; other values throw rather than silently
enabling collection. It also throws on an endpoint that is not a public HTTP(S) URL or root-relative path,
or that contains credentials, query or fragment. For an exact first-party beacon path render an extra
`<meta name="slimlytics-append-write-key" content="false">`; `slimlytics-gpc-mode` (`reduce`/`deny`) is
also read. Remove any existing tracker `<script>`. Tested against the event contracts of Livewire 3
(`livewire:navigated`), Inertia (`inertia:navigate`) and Turbo 8 (`turbo:load`); the package itself has
no Laravel or PHP dependency and works with any Laravel version using Vite (Laravel 9.19+).

## What it records

* **First page:** one page view for every full page load (classic Blade apps navigate this way).
* **Navigation:** one page view per `livewire:navigated`, `inertia:navigate` or `turbo:load` with a distinct
  path + query. Livewire and Turbo also fire these on initial load; the duplicate is skipped, as are
  fragment-only changes and reloads of the same URL. Calling `startLaravelTracking` again (Vite HMR)
  installs no second set of listeners.
* **Custom events (optional):** `analytics.event('signup_click', { plan: 'pro' })`. Elsewhere,
  `laravelAnalytics()` returns the started instance. The example uses a delegated
  `data-slimlytics-event` click handler so it survives page swaps.
* Sensitive query parameters are redacted by the core tracker. Form values are never captured, including
  Livewire `wire:model` inputs.

## Consent and disabling

* `SLIMLYTICS_REQUIRE_CONSENT=true` starts without collection; nothing is sent until
  `analytics.consent('granted')`. Granting counts the current page once; revoking drops queued events. The
  example banner asks on every full load; persist the choice (for example in a first-party preference) in your app.
* `SLIMLYTICS_DISABLED=true` installs no listeners and sends nothing; diagnostics report `disabled`. Use it
  in `local`/`testing` environments.
* Do Not Track and `#slimlytics-ignore=on` suppress collection. Global Privacy Control defaults to reduced
  collection without titles or custom properties.

## Installation diagnostics

`analytics.diagnostics()` returns local state without network calls, and `describeDiagnostics()` formats
it. The example exposes `window.slimlytics.status()` for the browser console.

| `status` / `reason` | Meaning |
| --- | --- |
| `misconfigured` / `missingWriteKey` | `SLIMLYTICS_WRITE_KEY` is empty or the partial is not included |
| `misconfigured` / `privateCredential` | An API token was supplied; it is refused and never sent or logged |
| `misconfigured` / `invalidWriteKey` | The value is not a site write key UUID |
| `disabled` / `duplicateInstall` | A Slimlytics script tag was found at startup; remove one installation |

Only the last four characters of the key are reported. Then run **Settings → Collection → Installation
check** ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. Everything in
`services.slimlytics` is rendered into every page, so never add API tokens there. Keep API tokens in
separate, non-rendered config (for example `services.slimlytics_api.token`) used only in PHP code such as
[server ingestion](SERVER_INGESTION.md). Don't expose Slimlytics settings through `VITE_*` variables
either; those are compiled into public assets. Any first-party proxy route must strip cookies and
`Authorization` headers before forwarding collection requests.

## Platform limits

* Browser only. Artisan commands, queues, API routes and server-side requests are not tracked; use
  [server ingestion](SERVER_INGESTION.md) for those.
* Browsers with JavaScript disabled do not send events. Livewire `wire:navigate.hover` prefetching records nothing.
* Inertia's `navigate` event fires after the URL changes but possibly before `<Head>` updates `document.title`.
* Full-page response caching works: the partial only contains public values.
* No Composer package, service provider or Blade directive is shipped; the copyable partial avoids a PHP
  dependency. No Packagist or npm publication is part of this change.
* The installation check reads served HTML, so its `scriptTag` check may not see a Vite-bundled tracker.
  Confirm with the `ingestion` check or the Network panel.
* The automated tests emulate Blade rendering of the partial (`{{ }}` escaping) in Node; PHP is not required.

## Testing

```sh
cd tracker
php examples/laravel/check-config.php  # standalone server-side privacy regression test
npm test -- --run tests/laravel.test.ts tests/laravel-example.test.ts
npm run check && npm run build   # emits dist/laravel.js importing ./nextjs.js and ./nuxt.js
cd ../frontend && npm test -- --run tests/laravel-docs.test.ts
```
