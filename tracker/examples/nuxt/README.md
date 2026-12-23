# Slimlytics Nuxt example

Minimal Nuxt app with a client-only Slimlytics plugin, router navigation, a custom event, an optional
consent banner and a disable flag.

```sh
cd tracker && npm ci && npm run build      # builds the local package this example links to
cd examples/nuxt
cp .env.example .env                       # fill in NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY and the endpoint
npm install && npm run dev
```

Allow http://localhost:3000 in site settings. Open it, then click **Pricing** and **Home**. After the
five-second batch interval inspect the `/api/collect/…` payloads: one page event per screen. **Start trial**
sends a `signup_click` event. See [docs/NUXT.md](../../../docs/NUXT.md) for the full guide.
