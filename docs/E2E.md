# Production-build browser tests

`frontend/e2e/` drives the **built production images** (the Compose smoke stack: Caddy,
SvelteKit `adapter-node` build, Rust backend, PostgreSQL) in Chromium, Firefox and WebKit with
Playwright. There is no dev server and no request mocking: the browser's own `fetch` does
sign-in, ingestion and every dashboard request.

## CI

`Browser E2E / playwright` runs on pull requests and pushes to `main`, even when the release
workflow reuses a tested build. Each run builds from the checkout on a fresh GitHub-hosted
Ubuntu VM with read-only contents access, no persisted checkout credentials and no repository
secrets. It generates local credentials and uses a unique Compose project and loopback port.
Build, readiness and browser failures fail the check without retries. This is an independent
check, not a deployment gate: it neither consumes nor marks release artifacts as tested.

## What it covers

| Spec | Checks |
| --- | --- |
| ingestion to rendered totals | UI sign-in; native-`fetch` ingestion through `/api/collect/{writeKey}`; workspace rollup totals; drilldown from a site card; overview page views and visitors; **traffic filter** (People vs All traffic, bots only in the latter); **date filter** via the picker (Last 7 days) and a shared `?from=&to=` link that must render `0`; Pages report per-path counts; the second site's own totals |
| failure paths | wrong password stays on `/login` with an alert; signed-out `/app` redirects to `/login` |
| permissions | another account cannot read a site over the API (403/404) or open it in the UI |
| privacy | collection from an origin outside the allowlist is rejected (403); a seeded `?email=` never appears in the UI |
| guard self-test | an injected uncaught exception is caught by the guard |

Every test fails on any uncaught browser exception, `console.error`, API `4xx`/`5xx` (unless a
test explicitly allows one, e.g. the wrong-password `401`) or failed request. Wrong totals fail
through exact `toHaveText` assertions computed from the seed plan.

## Fixtures

Each test registers its own `e2e-<uuid>@example.test` account with a random password and creates
sites on `e2e-<run>-*.example.test` whose collect allowlist is only the stack's own origin
(`frontend/e2e/support/seed.ts`). Events are a known mix of people page views, a custom event
(never counted as a page view) and page views flagged with the tracker's `webdriver` field (bots).
No customer data is used. In CI the database is destroyed with `docker compose down -v`.

## Diagnostics

On failure CI uploads only available `diagnostics.json` files for seven days. Setup failures
before the browser fixture starts appear in the failing step instead. Each file includes the test, project,
failure kinds and last 50 response statuses, methods and allowlisted route segments. It omits
free-form errors, credentials, query strings, screenshots, traces, videos and HAR files.

## Running locally

```sh
# From a fresh checkout with no .env:
./scripts/generate-env.sh
export COMPOSE_PROJECT_NAME=slimlytics-e2e-$$ HTTP_PORT=0
export COMPOSE_FILE=compose.yaml:compose.ci.yaml BIND_ADDRESS=127.0.0.1
docker compose up -d --build --wait --wait-timeout 180
export E2E_BASE_URL="http://$(docker compose port caddy 80)"
npm --prefix frontend/e2e ci
(cd frontend/e2e && npx playwright install --only-shell chromium firefox webkit)  # add --with-deps on Ubuntu
npm --prefix frontend/e2e test  # append -- --project=webkit for one browser
docker compose down -v  # only in the same shell with the disposable project selected
```

Only point `E2E_BASE_URL` at a disposable stack: the suite registers accounts and writes events.

The helpers that need no browser (sanitizer, seed plan, guard, CI wiring) are unit-tested by
`frontend/tests/e2e-harness.test.ts` in the normal `npm test` run.

## Maintenance

- Update the pinned Playwright dependency and lockfile together and reinstall the browsers.
- Selectors rely on accessible names (`Key metrics`, `Workspace totals`, `Date range: …`, the
  traffic radios) and the report table's `.report-label`; keep them stable or update the spec.
