# WordPress integration

`tracker/wordpress/slimlytics` is a small plugin: a settings page, one static script and a Site Health test. It
records every full page load and each in-page navigation once. The script reuses the router core behind the
[Next.js](NEXTJS.md) and [Django](DJANGO.md) integrations, so deduplication, consent, disabling and diagnostics
behave the same way. A runnable local site lives in
[`tracker/examples/wordpress`](../tracker/examples/wordpress).

Requires WordPress 6.5+ and PHP 8.1+.

## Install

1. In Slimlytics, add the site, then add your WordPress origin (for example `https://example.com`) to **Settings → Allowed origins**.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the unreleased plugin from this checkout:

   ```sh
   cd tracker && npm ci && npm run build   # writes the script into tracker/wordpress/slimlytics/assets
   cd wordpress && zip -r slimlytics.zip slimlytics
   ```

4. In WordPress, open **Plugins → Add New Plugin → Upload Plugin**, choose `slimlytics.zip` and activate it.
5. Under **Settings → Slimlytics**, enter the write key and the endpoint, for example
   `https://analytics.example.com/api/collect`.
6. Check **Tools → Site Health**, then clear any page cache or CDN. Remove an existing tracker snippet from your
   theme or header plugin.

### Settings

| Setting (option key) | Default | Meaning |
| --- | --- | --- |
| Write key (`write_key`) | empty | Public site write key |
| Endpoint (`endpoint`) | `/api/collect` | Public HTTP(S) URL or root-relative path; no credentials, query or fragment |
| Append write key (`append_write_key`) | on | Turn off for an exact [first-party beacon path](FIRST_PARTY_PROXY.md) |
| Require consent (`require_consent`) | off | Collect nothing until the visitor agrees |
| Disable collection (`disabled`) | off | Send nothing |
| Global Privacy Control (`gpc_mode`) | tracker default | `reduce` or `deny` |

Settings are one option, so WP-CLI works too:

```sh
wp option update slimlytics --format=json '{"write_key":"YOUR-WRITE-KEY","endpoint":"https://analytics.example.com/api/collect"}'
```

An invalid change is rejected as a whole and the saved settings stay. The settings page says why. WP-CLI does
not, so read the option back afterwards. A broken value that reaches the database another way disables
collection instead of guessing.

### Content Security Policy

The plugin emits no inline script. Allow your own origin in `script-src` and the analytics origin in
`connect-src`. For a nonce-based policy, add the nonce with WordPress's `wp_script_attributes` filter.

## What it records

* **First page:** one page view for every full page load, sent once consent is resolved. A page the browser prerenders
  counts only when the visitor opens it.
* **Navigation:** one page view for each `history.pushState` or Back/Forward with a distinct path + query, such
  as Query Loop pagination without a full reload. Fragment-only changes, repeats and `replaceState` are skipped.
* **Custom events (optional):** from any script that lists `slimlytics` as a dependency:

  ```php
  wp_enqueue_script( 'my-events', get_theme_file_uri( 'events.js' ), array( 'slimlytics' ), '1', array( 'strategy' => 'defer' ) );
  ```

  ```js
  window.slimlytics?.event('signup_click', { plan: 'pro' });
  ```

* Query strings are dropped except validated `utm_*` values, so search terms (`?s=`) and WooCommerce order keys
  are not sent. Page titles and form values are never sent. Paths that look sensitive, such as
  `/my-account/lost-password/`, are not sent at all.
* The dashboard, login page, draft previews and Customizer are not tracked.

## Consent

The tracker honors WP Consent API refusals even when **Require consent** is off. It waits until DOM ready
before assuming no provider is present, so load the provider by then. Earlier custom events are not buffered.
Without a provider, enable **Require consent** to wait for your banner's grant before counting the current page.
Withdrawing it stops collection and drops queued events. Use one of these:

* **A consent plugin that supports the [WP Consent API](https://wordpress.org/plugins/wp-consent-api/).** With
  that API active, the tracker follows the visitor's `statistics` choice, including changes in other tabs. If no
  recognised consent type (`optin` or `optout`) is defined, it stays off. If your consent plugin defines an opt-out region, it reports consent
  there until the visitor declines, and the tracker follows that.
* **Your own banner.** Call `slimlytics.consent('granted')` or `slimlytics.consent('denied')`. Each page starts
  without consent again, so remember the answer. The example's
  [`site.js`](../tracker/examples/wordpress/slimlytics-demo/site.js) keeps it in `localStorage` and rechecks it in
  other tabs and restored pages. If the WP Consent API loads later, its statistics choice replaces
  the fallback banner's choice. A subsequent manual denial still blocks collection.

The plugin sets no cookie. A consent plugin may set its own. Do Not Track and `#slimlytics-ignore` also suppress
collection, and Global Privacy Control defaults to reduced collection without custom properties.

## Disabling

* Tick **Disable collection**, or deactivate the plugin to remove its markup. Deleting it also deletes its settings.
* A staging copy usually shares production's database. Turn it off in its `wp-config.php`:

  ```php
  define( 'SLIMLYTICS_DISABLED', true );
  ```

* For one request, for example signed-in editors:

  ```php
  add_filter( 'slimlytics_disabled', fn( $disabled ) => $disabled || current_user_can( 'edit_posts' ) );
  ```

  Make sure your page cache does not serve signed-in pages to visitors. The filter cannot turn on a broken configuration.

## Installation diagnostics

**Tools → Site Health** and the settings page report these problems without printing values:

| Status | Problem |
| --- | --- |
| Critical | A private credential, invalid write key, unsafe endpoint, or an unknown or ambiguous setting |
| Critical | The script was not built or is missing |
| Recommended | No write key |
| Recommended | Plain permalinks: every page is `/` once the query string is dropped |
| Recommended | Published posts whose slug the tracker does not send (see [limits](#platform-limits)) |

In the browser console, `slimlytics.status()` gives a one-line result and `slimlytics.diagnostics()` the details:
status and reason (such as `missingWriteKey` or `duplicateInstall`), consent, counts and the last four characters
of the key. Neither makes a network call. If `slimlytics` is undefined, the script did not load; check the Network
panel, and exclude `slimlytics.js` from any "delay JavaScript" optimization. Then run
**Settings → Collection → Installation check** in Slimlytics ([TRACKING_HEALTH.md](TRACKING_HEALTH.md)).

## Credentials

The write key is public: it only accepts events for allowed origins. Every plugin setting is rendered into public
HTML. The plugin refuses to save known token prefixes and never renders one found in the database, but it cannot
recognise every secret. Keep API tokens out of these settings and use them only in server code such as
[server ingestion](SERVER_INGESTION.md). Only users with `manage_options` can open or save the settings page, and
the option is not exposed through the REST API. A first-party proxy must strip cookies and `Authorization` headers
before forwarding.

## Platform limits

* **Long and non-Latin slugs are not counted.** The tracker never sends a path with encoded characters or a
  segment longer than 32 characters, because such segments can carry private data. WordPress builds slugs from
  titles, so many posts exceed this. Site Health counts affected posts, but not parent pages or category slugs.
  Shorten the slug if you need the page counted; WordPress redirects the old post address.
* Plain permalinks (`/?p=123`) make every page count as `/`.
* Browser only. REST API, feeds, cron and visitors without JavaScript are not tracked.
* The theme must call `wp_head()`. Headless front ends, AMP pages and embeds are not tracked; use the integration
  for your front-end framework.
* A theme that calls `pushState` for something other than a page, such as a gallery with its own URLs, adds page views.
* Pages restored from the browser's back/forward cache are not counted again.
* Page caches keep serving old settings until cleared, including after you disable collection.
* On multisite, activate and configure each site separately, each with its own write key.
* The Slimlytics installation check reads served HTML and does not recognise this script, so its `scriptTag` check
  can fail on a working site. Confirm with the `ingestion` check or the Network panel.
* WordPress.com plans without plugin uploads cannot install it.
* The plugin is not published on WordPress.org and receives no automatic updates; upload a new build to update.

## Testing

```sh
cd tracker
npm test -- --run tests/wordpress.test.ts tests/wordpress-example.test.ts
npm run check && npm run build
bash wordpress/tests/run.sh          # needs Docker; starts the disposable example site
cd ../frontend && npm test -- --run tests/wordpress-docs.test.ts
```

The Node suite runs the built script on whole pages in jsdom with the plugin's markup emulated. `run.sh` runs the
PHP in a real WordPress and checks the pages anonymous visitors receive; the `WordPress integration` workflow runs
it on WordPress 6.5 with PHP 8.1 and on the current release. All passwords, keys and tokens are generated per run.
