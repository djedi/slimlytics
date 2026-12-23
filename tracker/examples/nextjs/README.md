# Slimlytics Next.js example

Minimal App Router app with route tracking, a custom event, an optional consent banner and a disable flag.

```sh
cd tracker && npm ci && npm run build      # builds the local package this example links to
cd examples/nextjs
cp .env.example .env.local                 # fill in NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY
# Set NEXT_PUBLIC_SLIMLYTICS_ENDPOINT to your collector URL (https://analytics.example.com/api/collect).
npm ci && npm run dev
```

Allow http://localhost:3000 in site settings. Open it, then click **Pricing** and **Home**. After the five-second batch interval inspect the
`/api/collect/…` payloads for one page event per screen. Clicking **Start trial** sends a `signup_click` event.
See [docs/NEXTJS.md](../../../docs/NEXTJS.md) for the full guide.
