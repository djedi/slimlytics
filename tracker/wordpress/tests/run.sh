#!/usr/bin/env bash
# Tests the plugin in the disposable example site (started here if needed): PHP behavior first, then
# what anonymous visitors get over HTTP. Overwrites the example's Slimlytics settings.
set -euo pipefail
example="$(cd "$(dirname "$0")/../../examples/wordpress" && pwd)"
bash "$example/start.sh" > /dev/null
cd "$example"
base="http://localhost:${WORDPRESS_PORT:-8088}"

wp() { docker compose run --rm -T cli wp "$@"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
count() { grep -o -- "$1" <<< "$2" | wc -l | tr -d ' '; }

wp eval-file /slimlytics-tests/plugin-test.php

for path in / /pricing/; do
  html="$(curl -fsS "$base$path")"
  [[ "$(count '<meta name="slimlytics-write-key"' "$html")" == 1 ]] || fail "$path renders the settings once"
  [[ "$(count 'plugins/slimlytics/assets/slimlytics.js' "$html")" == 1 ]] || fail "$path loads the script once"
done
script="$(grep -o 'http[^"]*plugins/slimlytics/assets/slimlytics.js[^"]*' <<< "$html")"
curl -fsS -o /dev/null "$script" || fail 'the script is served'
grep -q 'data-analytics-event="signup_click"' <<< "$html" || fail 'the demo event button is rendered'
echo 'ok - public pages load the tracker once'

login="$(curl -fsS "$base/wp-login.php")"
[[ "$login" != *slimlytics-write-key* ]] || fail 'the login page is not tracked'
echo 'ok - the login page is not tracked'

before="$(wp option get slimlytics --format=json)"
location="$(curl -sS -o /dev/null -w '%{redirect_url}' "$base/wp-admin/options-general.php?page=slimlytics")"
[[ "$location" == *wp-login.php* ]] || fail 'anonymous visitors cannot open the settings'
curl -sS -o /dev/null --data 'option_page=slimlytics&action=update&slimlytics[disabled]=1' "$base/wp-admin/options.php"
[[ "$(wp option get slimlytics --format=json)" == "$before" ]] || fail 'anonymous visitors cannot save settings'
echo 'ok - anonymous visitors cannot read or change the settings page'

wp plugin deactivate slimlytics > /dev/null
[[ "$(curl -fsS "$base/")" != *slimlytics-write-key* ]] || fail 'deactivating removes the tracker'
wp plugin activate slimlytics > /dev/null
echo 'ok - deactivating removes the tracker'
