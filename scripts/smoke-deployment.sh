#!/usr/bin/env bash
# Authenticated deployment smoke check. Signs in to a deployed Slimlytics as a dedicated
# synthetic account in Chromium and verifies the deployed revision, the dashboard and the
# summary API. See docs/E2E.md#deployment-smoke-checks.
#
# Required environment (never pass real customer credentials):
#   SMOKE_BASE_URL           HTTPS origin of the deployment (plain HTTP only on loopback)
#   SMOKE_EXPECTED_REVISION  full git commit id the deployment must report on /health
#   SMOKE_EMAIL              synthetic, non-admin fixture account
#   SMOKE_PASSWORD           its password
#   SMOKE_SITE_ID            the only site that account can see (a *.example.test domain)
set -Eeuo pipefail

missing=()
for name in SMOKE_BASE_URL SMOKE_EXPECTED_REVISION SMOKE_EMAIL SMOKE_PASSWORD SMOKE_SITE_ID; do
  [[ -n "${!name:-}" && -n "${!name// /}" ]] || missing+=("$name")
done
if ((${#missing[@]})); then
  printf 'Deployment smoke is missing configuration: %s\n' "${missing[*]}" >&2
  printf 'See docs/E2E.md#deployment-smoke-checks. Refusing to run.\n' >&2
  exit 2
fi

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root/frontend/e2e"
[[ -d node_modules/@playwright/test ]] || {
  printf 'Install the locked browser harness first: npm --prefix frontend/e2e ci\n' >&2
  exit 2
}
exec npx playwright test --config=smoke.config.ts "$@"
