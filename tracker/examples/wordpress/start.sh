#!/usr/bin/env bash
# Starts a disposable local WordPress with the Slimlytics plugin. Safe to run again to apply settings.
set -euo pipefail
cd "$(dirname "$0")"

port="${WORDPRESS_PORT:-8088}"

if [[ ! -f ../../wordpress/slimlytics/assets/slimlytics.js ]]; then
  echo 'Build the plugin script first: cd tracker && npm ci && npm run build' >&2
  exit 1
fi
if [[ ! -f .env ]]; then
  (umask 077 && printf 'DB_PASSWORD=%s\n' "$(openssl rand -hex 24)" > .env)
fi

wp() { docker compose run --rm -T cli wp "$@"; }

docker compose up -d --wait
if ! wp core is-installed 2>/dev/null; then
  # WP-CLI generates the admin password and prints it once.
  wp core install --url="http://localhost:$port" --title='Slimlytics example' \
    --admin_user=admin --admin_email=admin@example.test --skip-email
  wp rewrite structure '/%postname%/'
  wp post create --post_type=page --post_status=publish --post_title=Pricing --post_name=pricing \
    --post_content='[slimlytics_demo_signup]'
fi
wp plugin activate slimlytics slimlytics-demo

# The plugin validates this and rejects a private credential.
wp option update slimlytics --format=json "$(printf \
  '{"write_key":"%s","endpoint":"%s","require_consent":%s,"disabled":%s}' \
  "${SLIMLYTICS_WRITE_KEY:-}" "${SLIMLYTICS_ENDPOINT:-http://localhost:8080/api/collect}" \
  "${SLIMLYTICS_REQUIRE_CONSENT:-false}" "${SLIMLYTICS_DISABLED:-false}")"
wp eval 'foreach ( Slimlytics\diagnose() as $finding ) { WP_CLI::log( "[{$finding["status"]}] {$finding["message"]}" ); }'

echo "Open http://localhost:$port/ and http://localhost:$port/pricing/"
