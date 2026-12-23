# Shopify integration

`tracker/shopify` is an extension-only Shopify app. It contains one theme app extension with an **app embed**: a
settings block and one static script, with no server and no Admin API access. The script reuses the router core behind
the [WordPress](WORDPRESS.md) and [Next.js](NEXTJS.md) integrations, so deduplication, disabling and diagnostics behave
the same way. An example theme with an offline preview lives in
[`tracker/examples/shopify`](../tracker/examples/shopify).

Slimlytics is not published on the Shopify App Store. You deploy the app to your own store.

## Install

You need the [Shopify CLI](https://shopify.dev/docs/api/shopify-cli), a Shopify developer account, and an Online
Store 2.0 theme.

1. In Slimlytics, add the site, then add every storefront origin to **Settings → Allowed origins**: your primary
   domain, any market domains, and `https://YOUR-STORE.myshopify.com` if you preview there.
2. Copy the site **write key** (a UUID) from Settings.
3. Build the script, then link and deploy the app from this checkout:

   ```sh
   cd tracker && npm ci && npm run build   # writes the script into the extension's assets folder
   cd shopify
   shopify app config link                 # create or choose your own app
   shopify app deploy
   ```

   After linking, verify the generated configuration retains empty `[access_scopes]` (`scopes = ""`) before deploying.
   Use `shopify app dev` instead of `deploy` to try it on a development store first.
4. In your Shopify developer dashboard, choose **custom distribution** for the app and install it on your store with
   the generated link. Do not submit it for App Store review.
5. Open **Online Store → Themes → Customize → App embeds**, turn on **Slimlytics**, enter the write key and the full
   collector endpoint, for example `https://analytics.example.com/api/collect`, and save.
6. Remove any Slimlytics snippet pasted into `theme.liquid`. Open the storefront and check
   [the diagnostics](#installation-diagnostics).

App embeds are off until you turn them on, and belong to one theme. Turn it on again after publishing another theme.

### Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| Write key | empty | Public site write key |
| Collector endpoint | empty | Full public `https://` address; no credentials, query or fragment |
| Append write key to endpoint | on | Turn off for an exact [first-party beacon address](FIRST_PARTY_PROXY.md) |
| Require explicit consent everywhere | off | See [Consent](#consent) |
| Disable collection | off | Send nothing |
| Global Privacy Control | Reduce | Reduce collection, or collect nothing |

## What it records

* **First page:** one page view for each full page load, sent once consent is resolved. A prerendered page counts only
  when the visitor opens it.
* **Navigation:** if a theme changes the address in place, each new path counts once, including Back and Forward.
  Query-only changes such as filters, sorting and `?variant=` do not count, nor do fragments and `replaceState`.
* **Custom events (optional):** from theme JavaScript:

  ```js
  window.slimlytics?.event('add_to_cart', { product: 'demo-mug' });
  ```

  Call it from a handler, not while the page loads. Events before consent are dropped. Never pass customer names,
  emails, addresses or order numbers. The example's
  [`slimlytics-demo.js`](../tracker/examples/shopify/theme/assets/slimlytics-demo.js) covers product forms. Themes with
  an AJAX cart still fire `submit`, so it counts attempts, not successful additions.
* Query strings are dropped except validated `utm_*` values, so search terms (`?q=`) are not sent. Page titles and form
  values are never sent.
* The theme editor is not tracked. Theme previews and your own visits are; open the store once with
  `#slimlytics-ignore` to exclude your browser.

## Consent

The script follows Shopify's [Customer Privacy API](https://shopify.dev/docs/api/customer-privacy). It asks Shopify to
load the API and collects nothing until `analyticsProcessingAllowed()` returns `true`. If the API is missing or fails,
collection stays off.

* **Default:** Shopify decides where consent is needed, from **Settings → Customer privacy**. Visitors elsewhere are
  counted without being asked. Configure your regions there and turn on Shopify's cookie banner.
* **Require explicit consent everywhere:** also waits until the visitor has answered yes to analytics, in every region.
  Shopify's banner appears only in the regions you configure, so show your own panel elsewhere.
* **Your own panel:** save the answer with `Shopify.customerPrivacy.setTrackingConsent({ analytics: true }, callback)`.
  Shopify remembers it across pages and the script follows it. The example theme does this.

Withdrawal stops collection and drops queued events. Changes in another tab apply when the visitor returns.
`slimlytics.consent('denied')` refuses for the current page, and `slimlytics.consent('granted')` lifts only that
refusal; it cannot override Shopify.

The app embed sets no cookie. Shopify sets its own. Do Not Track and `#slimlytics-ignore` also suppress collection.

## Disabling

Tick **Disable collection**, or turn the app embed off to remove its markup. Uninstalling the app removes it from every
theme.

## Installation diagnostics

Run `slimlytics.status()` in the storefront's browser console:

| Result | Meaning |
| --- | --- |
| `Slimlytics active` | This page was counted |
| `… waiting for visitor consent` | Shopify does not allow analytics for this visitor yet |
| `… Customer Privacy API is unavailable` | Shopify's consent script is blocked, or the theme lacks `content_for_header` |
| `… this page was not counted` | Its address is withheld ([limits](#platform-limits)), or Do Not Track or `#slimlytics-ignore` is on |
| `Slimlytics disabled: …` | Disabled, in the theme editor, or a second Slimlytics snippet was found |
| `Slimlytics misconfigured: …` | The write key is missing or is not a site UUID |
| `slimlytics is not defined` | The app embed is off, the script was blocked or not built, or the endpoint is not a full `https://` address; the console warning says so |

`slimlytics.diagnostics()` returns the details, including consent, counts and the last four characters of the key.
Neither makes a network call. "Counted" means handed to the network: a `403` from the collector in the Network panel
means the storefront origin is not in **Allowed origins**.

## Credentials

The write key is public: it only accepts events for allowed origins. Every app embed setting is visible to visitors and
to anyone who can read the theme. The block does not render a write key that is not UUID-shaped, or an endpoint
containing `@`, `?` or `#`, and the script refuses known token prefixes. It cannot recognise every secret, and a
rejected value stays saved in the theme's settings. If you paste a token by mistake, clear the field and revoke the
token. Use API tokens only in server code such as [server ingestion](SERVER_INGESTION.md).

The app needs no access scopes. Do not commit the configuration that `shopify app config link` writes.

## Platform limits

* **Long and non-Latin product addresses are not counted.** The tracker never sends a path with encoded characters or a
  segment longer than 32 characters, because such segments can carry private data. Shopify builds handles from product
  titles, so many products can exceed this. Shorten the handle and keep Shopify's redirect if you need the page counted.
* **Checkout is not measured.** App embeds run only on Online Store pages, not on checkout or the thank you and order
  status pages. There is therefore no purchase event. A Shopify custom pixel is not a workaround: its sandboxed frame
  does not send your storefront's origin, so the collector rejects it. New customer account pages are not measured either.
* Browser only. Headless storefronts such as Hydrogen, the Shop app and POS are not tracked; use the integration for
  your front-end framework.
* Vintage themes without app embed support cannot use it.
* Pages restored from the browser's back/forward cache are not counted again.
* An endpoint on a relative path or a Shopify app proxy is not supported.
* The Slimlytics installation check reads served HTML and does not recognise this script, so its `scriptTag` check can
  fail on a working store. Password-protected development stores also hide their pages from it. Confirm with the
  `ingestion` check or the Network panel.
* A custom app does not update itself; build and deploy again to update.

## Testing

```sh
cd tracker
npm test -- --run tests/shopify.test.ts tests/shopify-example.test.ts
npm run check && npm run build
cd ../frontend && npm test -- --run tests/shopify-docs.test.ts
```

The suite runs the built script on whole pages in jsdom, using the real app embed block and example theme. Liquid and
the Customer Privacy API are emulated, so it does not prove behavior on Shopify itself. Before relying on a new build,
run `shopify app dev` on a development store and check a first page, a product, an accepted and a declined visit, and
the theme editor. All write keys and tokens in tests are generated per run.
