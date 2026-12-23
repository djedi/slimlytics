# Slimlytics Next.js example

Minimal App Router app with route tracking, a custom event, an optional consent banner and a disable flag.

```sh
cd tracker && npm ci && npm run build      # builds the local package this example links to
cd examples/nextjs
cp .env.example .env.local                 # fill in NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY
# Also set NEXT_PUBLIC_SLIMLYTICS_ENDPOINT to your collector URL or SLIMLYTICS_ORIGIN to its origin.
npm ci && npm run dev
```

Allow http://localhost:3000 in site settings. Open it, then click **Pricing** and **Home**. After the five-second batch interval the Network panel shows one
`/api/collect/…` request per screen, and clicking **Start trial** sends a `signup_click` event.
See [docs/NEXTJS.md](../../../docs/NEXTJS.md) for the full guide.
