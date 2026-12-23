# Slimlytics Shopify example

A minimal Shopify theme with one optional event (`add_to_cart`) and a consent panel, plus an offline preview that
renders it with the real app embed block and script. The preview needs only Node 22+, not a Shopify account.

```sh
cd tracker && npm ci && npm run build     # builds the app embed's script
node examples/shopify/preview.mjs
```

Open <http://localhost:9393/>, then the product, and press **Add to cart**. The terminal prints what a collector would
receive: one `pageview` per page, then `add_to_cart`. The write key is generated on each start. Run
`slimlytics.status()` in the browser console for the installation status.

| Variable | Effect |
| --- | --- |
| `CONSENT_REGION=true` | Imitate a visitor from a region where Shopify requires consent |
| `SLIMLYTICS_REQUIRE_CONSENT=true` | Require explicit consent everywhere |
| `SLIMLYTICS_DISABLED=true` | Turn collection off |
| `DESIGN_MODE=true` | Imitate the theme editor, where nothing is collected |
| `SLIMLYTICS_WRITE_KEY`, `SLIMLYTICS_ENDPOINT` | Send to a real local Slimlytics; allow `http://localhost:9393` in site settings |
| `PORT` | Change the port from 9393 |

The preview is not Shopify. `liquid.mjs` supports only the Liquid used here and rejects anything else, and
`customer-privacy.js` imitates Shopify's consent API. To try the theme on a development store, follow
[docs/SHOPIFY.md](../../../docs/SHOPIFY.md) and run `shopify theme dev --path theme`.

Test with `npm test -- --run tests/shopify.test.ts tests/shopify-example.test.ts` in `tracker/`.
