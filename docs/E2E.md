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

## Deployment smoke checks

`scripts/smoke-deployment.sh` (spec: `frontend/e2e/smoke/deployment.spec.ts`, config:
`frontend/e2e/smoke.config.ts`) checks a deployed instance with an authenticated session.
It reuses the browser journey's sign-in and browser guard, but it never registers accounts or
creates sites on the target. In Chromium it:

1. requires `/health` to report **exactly** `SMOKE_EXPECTED_REVISION` (the backend reads
   `SLIMLYTICS_REVISION`; `deploy-production.sh` persists it in `.deploy-revision.env` and checks it again after deploying)
   and requires `/ready` to return 200;
2. signs in over the API and **aborts before writing anything** unless the account is
   non-admin, `/api/admin/overview` refuses it (403), and it can see exactly one site,
   `SMOKE_SITE_ID`, on a `*.example.test` domain;
3. signs in through the real login form;
4. sends one marker page view (`/smoke/<run>`) with the browser's own `fetch`. The marker is
   flagged as automation, so it only shows under All traffic;
5. checks `/api/sites/summary` for the sole site's exact view and trend counts in both modes,
   and requires today's overview to contain integer metrics, a non-empty trend and an
   All-traffic page view count that rose by exactly 1. People page views must not change;
6. requires the dashboard to show the same People and All-traffic numbers as the API.

Any uncaught exception, `console.error`, API 4xx/5xx or failed request also fails the run,
and the run keeps the same sanitized `diagnostics.json`.

| Variable | Meaning |
| --- | --- |
| `SMOKE_BASE_URL` | HTTPS origin (plain HTTP only on loopback) |
| `SMOKE_EXPECTED_REVISION` | full 40/64-hex commit id; branch names and short ids are rejected |
| `SMOKE_EMAIL`, `SMOKE_PASSWORD` | the synthetic fixture account |
| `SMOKE_SITE_ID` | the fixture's only site |

If any variable is missing or invalid, the script exits nonzero. The error names each
variable but never prints its value, and no browser starts.

**Fixture (one-time, by an operator):** register a dedicated account (e.g.
`smoke@example.test` or `smoke-<lowercase-id>@example.test`), keep it non-admin, and grant
it only the `viewer` role on one dedicated site owned by a separate operator account
on a `*.example.test` domain with timezone UTC. Its collect allowlist must contain only the
deployment's own origin. Never use a real customer or admin account. The only data the smoke
writes is one automated page view per run in that site.

**CI:**
- `Browser E2E` builds a disposable stack with `SLIMLYTICS_REVISION=${{ github.sha }}`.
  `scripts/provision-smoke-fixture.mjs` (loopback only) creates a throwaway fixture, and the
  smoke runs against it on every PR.
- `Deployment smoke` runs by `workflow_dispatch` on main with read-only permissions. Restrict
  the GitHub environment to main and require operator approval before releasing secrets. Its only
  input is `revision`. It reads `vars.SMOKE_BASE_URL`, `vars.SMOKE_SITE_ID`,
  `secrets.SMOKE_EMAIL` and `secrets.SMOKE_PASSWORD` from the `deployment-smoke` GitHub
  environment. A successful `deploy-production.sh` prints the exact command:
  `gh workflow run deployment-smoke.yml -f revision=<sha>`.

Run it locally against the disposable stack from [Running locally](#running-locally):

```sh
fixture=$(mktemp)
node scripts/provision-smoke-fixture.mjs "$E2E_BASE_URL" > "$fixture" || exit 1
set -a; . "$fixture"; rm -f "$fixture"
SMOKE_EXPECTED_REVISION=$SLIMLYTICS_REVISION; set +a   # start with compose.ci.yaml overlay and export SLIMLYTICS_REVISION=$(git rev-parse HEAD)
docker compose exec -T db psql -U slimlytics -d slimlytics -v ON_ERROR_STOP=1 \
  -v site="$SMOKE_SITE_ID" -v email="$SMOKE_EMAIL" <<'SQL'
UPDATE site_memberships SET role='viewer'
WHERE site_id=:'site' AND user_id=(SELECT id FROM users WHERE email=:'email');
SQL
bash scripts/smoke-deployment.sh
```

## Maintenance

- Update the pinned Playwright dependency and lockfile together and reinstall the browsers.
- Selectors rely on accessible names (`Key metrics`, `Workspace totals`, `Date range: …`, the
  traffic radios) and the report table's `.report-label`; keep them stable or update the spec.
