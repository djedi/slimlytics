#!/usr/bin/env bash
set -Eeuo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

remote_host="${SLIMLYTICS_DEPLOY_HOST:-slimdeploy@cheap.redseam.com}"
remote_app="${SLIMLYTICS_DEPLOY_PATH:-/home/dustin/apps/slimlytics}"
public_url="${SLIMLYTICS_PUBLIC_URL:-https://slimlytics.com}"
public_url="${public_url%/}"
retain_releases="${SLIMLYTICS_RETAIN_RELEASES:-5}"
alert_webhook="${SLIMLYTICS_DEPLOY_ALERT_WEBHOOK:-}"
deploy_user="slimdeploy"
# Exit status when a failed release is left in place because rollback is not provably safe.
rollback_refused_status=75
sentinel_name=".slimlytics-deployment"
sentinel_value="slimlytics-production-v1"
skip_checks=false
prebuilt=""

usage() {
  cat <<'EOF'
Usage: scripts/deploy-production.sh [--skip-checks] [--prebuilt DIR]

Builds, backs up, deploys, and verifies Slimlytics production.

  --prebuilt DIR  Ship release artifacts from scripts/build-prebuilt.sh instead of
                  compiling on the server (images are only packaged there).

Environment overrides:
  SLIMLYTICS_DEPLOY_HOST       Dedicated slimdeploy SSH destination
                               (default: slimdeploy@cheap.redseam.com)
  SLIMLYTICS_DEPLOY_PATH       Canonical remote app directory
  SLIMLYTICS_PUBLIC_URL        HTTPS public base URL
  SLIMLYTICS_RETAIN_RELEASES   Source rollback snapshots to keep (default: 5)
  SLIMLYTICS_DEPLOY_ALERT_WEBHOOK
                               Optional HTTPS webhook that receives a JSON alert when
                               a failed release cannot be rolled back safely

A failed release is rolled back only to a verified known-good snapshot whose recorded
migrations exactly match the live database's applied migrations. Otherwise the release
is left in place, an ALERT is raised and the script exits 75. Data, backups and
migration history are never reverted automatically.
EOF
}

while (($#)); do
  case "$1" in
    --skip-checks) skip_checks=true ;;
    --prebuilt)
      [[ $# -ge 2 ]] || { printf -- '--prebuilt requires a directory.\n' >&2; exit 2; }
      prebuilt="$2"
      shift
      ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

[[ "$retain_releases" =~ ^[1-9][0-9]*$ ]] || {
  printf 'SLIMLYTICS_RETAIN_RELEASES must be a positive integer.\n' >&2
  exit 2
}
[[ "$remote_host" =~ ^slimdeploy@[A-Za-z0-9.-]+$ ]] || {
  printf 'SLIMLYTICS_DEPLOY_HOST must use the dedicated slimdeploy account and a hostname without shell metacharacters.\n' >&2
  exit 2
}
[[ "$remote_app" =~ ^/[A-Za-z0-9._/-]+$ && "$remote_app" != */../* && "$remote_app" != */.. ]] || {
  printf 'SLIMLYTICS_DEPLOY_PATH must be a canonical absolute path without whitespace or traversal.\n' >&2
  exit 2
}
[[ "$public_url" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?$ ]] || {
  printf 'SLIMLYTICS_PUBLIC_URL must be an HTTPS origin without a path.\n' >&2
  exit 2
}
[[ -z "$alert_webhook" || "$alert_webhook" =~ ^https://[A-Za-z0-9.-]+(:[0-9]+)?(/[A-Za-z0-9._~/%-]*)?$ ]] || {
  printf 'SLIMLYTICS_DEPLOY_ALERT_WEBHOOK must be an HTTPS URL without query or credentials.\n' >&2
  exit 2
}
[[ -f "$sentinel_name" ]] && [[ "$(<"$sentinel_name")" == "$sentinel_value" ]] || {
  printf 'Local Slimlytics deployment sentinel is missing or invalid.\n' >&2
  exit 1
}

if [[ -n "$prebuilt" ]]; then
  for artifact in backend/slimlytics-backend backend/Dockerfile frontend/build frontend/Dockerfile scalar-assets.json; do
    [[ -e "$prebuilt/$artifact" ]] || { printf 'Prebuilt artifact missing: %s/%s\n' "$prebuilt" "$artifact" >&2; exit 1; }
  done
fi

for command in git rsync ssh python3 make npm node; do
  command -v "$command" >/dev/null || { printf 'Required command not found: %s\n' "$command" >&2; exit 1; }
done

if [[ -n "$(git status --porcelain)" ]]; then
  printf 'Refusing to deploy a dirty working tree. Commit the release first.\n' >&2
  git status --short >&2
  exit 1
fi

branch="$(git branch --show-current)"
[[ "$branch" == "main" ]] || { printf 'Refusing to deploy branch %s; expected main.\n' "$branch" >&2; exit 1; }

git fetch --quiet origin main
revision="$(git rev-parse HEAD)"
remote_revision="$(git rev-parse origin/main)"
[[ "$revision" == "$remote_revision" ]] || {
  printf 'Refusing to deploy: local HEAD is not origin/main. Push first.\n' >&2
  exit 1
}
short_revision="$(git rev-parse --short=12 HEAD)"
stamp="$(date -u +%Y%m%dT%H%M%SZ)"
rollback_root="$(dirname "$remote_app")/.slimlytics-releases"
rollback_dir="$rollback_root/${stamp}-${short_revision}"
# Immutable (0444, never overwritten) records of releases that passed every post-deploy check.
known_good_root="$(dirname "$remote_app")/.slimlytics-known-good"
release_compat=(python3 -I "$repo_root/scripts/release_compat.py")
work_dir="$(mktemp -d)"
trap 'rm -rf -- "$work_dir"' EXIT
# Run identical code on the host at promotion, snapshot and restore. Match rsync exclusions.
fingerprint=$(cat <<'PY'
import hashlib, os, stat
from pathlib import Path
h = hashlib.sha256()
def visit(root):
    for path in sorted(root.iterdir()):
        if path.name in {'.env', 'backups', '.git', 'target', 'node_modules', '.svelte-kit', 'build', 'dist'} or path.name.startswith('.deploy-lock') or str(path) in {'.prebuilt', 'data/geoip'}:
            continue
        mode = path.lstat().st_mode
        if stat.S_ISDIR(mode):
            visit(path)
        elif stat.S_ISREG(mode):
            h.update(os.fsencode(path) + bytes([0]) + str(mode).encode() + bytes([0]))
            digest = hashlib.sha256()
            with path.open('rb') as stream:
                for chunk in iter(lambda: stream.read(1048576), b''):
                    digest.update(chunk)
            h.update(digest.digest())
        else:
            raise SystemExit('Unexpected link or special file in release')
visit(Path('.'))
print(h.hexdigest())
PY
)
snapshot_status=unknown
snapshot_reason='no source snapshot was taken'
snapshot_revision=''
snapshot_digest=''
known_good_record="$work_dir/known-good.json"
lock_name=".deploy-lock"
lock_token="${stamp}-${short_revision}-$$"
lock_acquired=false
rollback_started=false

if ! $skip_checks; then
  make test
  make check
  make build
  npm --prefix frontend exec -- redocly lint docs/openapi.json --config redocly.yaml --format stylish
  npm --prefix frontend audit --audit-level=high
fi

if [[ -n "$prebuilt" ]]; then
  expected_scalar_assets_json="$(<"$prebuilt/scalar-assets.json")"
else
  expected_scalar_assets_json="$(node frontend/scripts/verify-api-docs-build.mjs --json)"
fi

essh=(ssh -o BatchMode=yes "$remote_host")

# Runs a script from stdin on the remote host. The whole script is read before it starts and it
# runs with stdin from /dev/null, so a command inside it that reads stdin (docker compose exec,
# ssh, read) cannot swallow the rest of the script and let bash exit 0 having skipped it.
remote_script() {
  local command='script="$(cat)" && exec bash -c "$script" bash' argument quoted
  for argument in "$@"; do
    printf -v quoted '%q' "$argument"
    command+=" $quoted"
  done
  "${essh[@]}" "$command </dev/null"
}

release_lock() {
  if ! $lock_acquired; then
    return 0
  fi
  remote_script "$remote_app" "$deploy_user" "$sentinel_name" "$sentinel_value" "$lock_name" "$lock_token" <<'REMOTE'
set -Eeuo pipefail
app=$1
deploy_user=$2
sentinel=$3
sentinel_value=$4
lock_name=$5
lock_token=$6
[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]]
[[ -d "$app" && "$(realpath -e -- "$app")" == "$app" ]]
[[ -f "$app/$sentinel" && "$(<"$app/$sentinel")" == "$sentinel_value" ]]
lock="$app/$lock_name"
tombstone="$app/$lock_name.releasing.$lock_token"
if [[ -L "$lock" && "$(readlink -- "$lock")" == "$lock_token" ]]; then
  mv -- "$lock" "$tombstone"
  rm -- "$tombstone"
fi
REMOTE
  lock_acquired=false
}

printf 'Acquiring exclusive production deployment lock...\n'
lock_acquired=true
trap 'release_lock; rm -rf -- "$work_dir"' EXIT
remote_script "$remote_app" "$deploy_user" "$sentinel_name" "$sentinel_value" "$lock_name" "$lock_token" <<'REMOTE'
set -Eeuo pipefail
app=$1
deploy_user=$2
sentinel=$3
sentinel_value=$4
lock_name=$5
lock_token=$6
[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing deployment from an unexpected or root remote account.' >&2; exit 1; }
[[ -d "$app" && "$(realpath -e -- "$app")" == "$app" ]] || { echo 'Deployment target is not the canonical app path.' >&2; exit 1; }
[[ -f "$app/$sentinel" && "$(<"$app/$sentinel")" == "$sentinel_value" ]] || { echo 'Deployment target sentinel is invalid.' >&2; exit 1; }
lock="$app/$lock_name"
if ! ln -s -- "$lock_token" "$lock"; then
  echo "Another deployment holds $lock. Refusing concurrent deployment." >&2
  exit 1
fi
REMOTE

printf 'Preparing production rollback snapshot and database backup...\n'
remote_script "$remote_app" "$rollback_dir" "$rollback_root" "$retain_releases" "$deploy_user" "$sentinel_name" "$sentinel_value" "$lock_name" "$lock_token" "$known_good_root" <<'REMOTE'
set -Eeuo pipefail
app=$1
rollback=$2
rollback_root=$3
retain=$4
deploy_user=$5
sentinel=$6
sentinel_value=$7
lock_name=$8
lock_token=$9
known_good_root=${10}

[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing deployment from an unexpected or root remote account.' >&2; exit 1; }
[[ -d "$app" ]] || { echo "Missing app directory: $app" >&2; exit 1; }
mkdir -p -m 0700 -- "$known_good_root"
[[ "$(realpath -e -- "$known_good_root")" == "$known_good_root" ]] || { echo 'Invalid known-good record root.' >&2; exit 1; }
[[ -O "$known_good_root" ]] || exit 1

[[ "$(realpath -e -- "$app")" == "$app" ]] || { echo "Deployment path is not canonical: $app" >&2; exit 1; }
[[ -f "$app/$sentinel" ]] && [[ "$(<"$app/$sentinel")" == "$sentinel_value" ]] || { echo 'Invalid production sentinel.' >&2; exit 1; }
[[ -L "$app/$lock_name" && "$(readlink -- "$app/$lock_name")" == "$lock_token" ]] || { echo 'Deployment lock was lost or replaced.' >&2; exit 1; }
[[ -f "$app/.env" ]] || { echo 'Missing production .env.' >&2; exit 1; }
[[ -f "$app/compose.yaml" && -f "$app/compose.proxy.yaml" ]] || { echo 'Missing production Compose files.' >&2; exit 1; }
[[ "$(realpath -e -- "$rollback_root")" == "$rollback_root" && "$(dirname "$rollback")" == "$rollback_root" ]] || { echo 'Invalid rollback root.' >&2; exit 1; }
command -v rsync >/dev/null
command -v docker >/dev/null
chmod 0700 "$known_good_root"
mkdir "$rollback"
rsync -ac --delete \
  --exclude .env --exclude backups --exclude .git --exclude '.deploy-lock*' \
  --exclude target --exclude node_modules --exclude .svelte-kit --exclude build --exclude dist --exclude /data/geoip \
  --exclude /.prebuilt \
  "$app/" "$rollback/"
cd "$app"
./scripts/backup.sh
find "$rollback_root" -mindepth 1 -maxdepth 1 -type d -print | sort -r | tail -n +$((retain + 1)) |
  while IFS= read -r old; do
    [[ "$old" == "$rollback_root/"* && "${old##*/}" =~ ^[0-9]{8}T[0-9]{6}Z-[a-f0-9]+$ && "$old" != "$rollback" ]] || continue
    rm -rf -- "$old"
  done
REMOTE

# Identify the snapshot's release and fingerprint it so rollback restores exactly these bytes.
# Rollback is only ever offered to a snapshot whose revision has an immutable known-good record
# that matches the snapshot's migrations; anything else is "unknown" and is refused later.
printf 'Recording rollback snapshot identity and migration compatibility...\n'
snapshot_info="$work_dir/snapshot-info.txt"
remote_script "$remote_app" "$rollback_dir" "$known_good_root" "$deploy_user" "$lock_name" "$lock_token" "$fingerprint" >"$snapshot_info" <<'REMOTE'
set -Eeuo pipefail
app=$1
rollback=$2
known_good_root=$3
deploy_user=$4
lock_name=$5
lock_token=$6
[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing deployment from an unexpected or root remote account.' >&2; exit 1; }
[[ -L "$app/$lock_name" && "$(readlink -- "$app/$lock_name")" == "$lock_token" ]] || { echo 'Deployment lock was lost or replaced.' >&2; exit 1; }
cd "$rollback"
revision="$(cat .deploy-revision 2>/dev/null || true)"
[[ "$revision" =~ ^[0-9a-f]{40}$ ]] || revision=''
printf 'revision %s\n' "$revision"
digest="$(python3 -I -c "$7")"
printf 'digest %s\n' "$digest"
record="$known_good_root/$revision.json"
if [[ -n "$revision" && ! -L "$record" && -f "$record" && -O "$record" ]] &&
  python3 -I -c 'import os, stat, sys; sys.exit(stat.S_IMODE(os.lstat(sys.argv[1]).st_mode) != 0o444)' "$record"; then
  printf 'record present\n'
else
  printf 'record absent\n'
fi
shopt -s nullglob
for migration in migrations/*.sql; do
  [[ -f "$migration" ]] && sha384sum -- "$migration"
done
REMOTE
snapshot_listing="$work_dir/snapshot-migrations.txt"
snapshot_record_state=absent
: >"$snapshot_listing"
while IFS= read -r line; do
  case "$line" in
    'revision '*) snapshot_revision="${line#revision }" ;;
    'digest '*) snapshot_digest="${line#digest }" ;;
    'record present') snapshot_record_state=present ;;
    'record absent') snapshot_record_state=absent ;;
    *) printf '%s\n' "$line" >>"$snapshot_listing" ;;
  esac
done <"$snapshot_info"
[[ "$snapshot_digest" =~ ^[0-9a-f]{64}$ ]] || { printf 'Could not fingerprint the rollback snapshot.\n' >&2; exit 1; }
if [[ -z "$snapshot_revision" ]]; then
  snapshot_reason='the running release has no recorded revision'
elif [[ "$snapshot_record_state" != present ]]; then
  snapshot_reason="running release $snapshot_revision has no known-good record"
else
  remote_script "$known_good_root/$snapshot_revision.json" >"$known_good_record" <<'REMOTE'
set -Eeuo pipefail
cat -- "$1"
REMOTE
  if snapshot_check="$("${release_compat[@]}" verify-snapshot --record "$known_good_record" --revision "$snapshot_revision" --listing "$snapshot_listing" 2>&1)"; then
    if images=$(python3 -I - "$known_good_record" "$snapshot_digest" <<'PY'
import json, re, sys
digest, backend, frontend = json.load(open(sys.argv[1]))['artifacts']
if digest != sys.argv[2] or not all(re.fullmatch('sha256:[a-f0-9]{64}', x) for x in (backend, frontend)):
    sys.exit(1)
print(backend, frontend)
PY
    ); then
      read -r backend_image frontend_image <<<"$images"
      snapshot_status=verified
      snapshot_reason=''
      printf 'Rollback target is known-good release %s.\n' "$snapshot_revision"
    else
      snapshot_reason='snapshot or image identity is unknown'
    fi
  else
    snapshot_reason="${snapshot_check#refused: }"
  fi
fi
[[ "$snapshot_status" == verified ]] ||
  printf 'Warning: no safe automatic rollback is available for this deployment (%s).\n' "$snapshot_reason" >&2

# Raises an operator alert: always on stderr, and as JSON to the optional webhook. The payload
# carries only revisions and the reason, never credentials, database contents or customer data.
alert() {
  printf 'ALERT: %s\n' "$1" >&2
  [[ -n "$alert_webhook" ]] || return 0
  ALERT_WEBHOOK="$alert_webhook" ALERT_TEXT="$1" FAILED_REVISION="$revision" KNOWN_GOOD_REVISION="$snapshot_revision" \
    python3 -I - <<'PY' || printf 'Warning: alert webhook delivery failed.\n' >&2
import json
import os
import urllib.request

body = json.dumps({
    'event': 'slimlytics.deploy.rollback',
    'text': os.environ['ALERT_TEXT'],
    'failedRevision': os.environ['FAILED_REVISION'],
    'knownGoodRevision': os.environ['KNOWN_GOOD_REVISION'] or None,
}).encode()
request = urllib.request.Request(
    os.environ['ALERT_WEBHOOK'], data=body, method='POST', headers={'Content-Type': 'application/json'}
)
with urllib.request.urlopen(request, timeout=15) as response:
    if response.status >= 300:
        raise SystemExit(1)
PY
}

read_history() {
  remote_script "$remote_app" "$deploy_user" "$lock_name" "$lock_token" <<'REMOTE'
set -Eeuo pipefail
app=$1
deploy_user=$2
lock_name=$3
lock_token=$4
[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing rollback from an unexpected or root remote account.' >&2; exit 1; }
[[ -L "$app/$lock_name" && "$(readlink -- "$app/$lock_name")" == "$lock_token" ]] || { echo 'Deployment lock was lost or replaced before rollback.' >&2; exit 1; }
cd "$app"
# Read-only query; the tab-separated row format is version, success (t/f), SQLx checksum hex.
printf '%s\n' "SELECT version::text || chr(9) || CASE WHEN success THEN 't' ELSE 'f' END || chr(9) || encode(checksum, 'hex') FROM _sqlx_migrations ORDER BY version;" |
  docker compose -f compose.yaml -f compose.proxy.yaml exec -T db \
    sh -ec 'exec psql -X -q -v ON_ERROR_STOP=1 -At -U "$POSTGRES_USER" -d "$POSTGRES_DB"'
REMOTE
}

apply_complete=false
rollback() {
  local trapped_status=$?
  local exit_code="${1:-$trapped_status}"
  if $rollback_started; then
    exit "$exit_code"
  fi
  rollback_started=true
  trap - ERR
  trap '' HUP INT TERM
  printf 'Deployment of %s failed or was interrupted (status %s); checking rollback compatibility...\n' "$short_revision" "$exit_code" >&2
  if ! $apply_complete; then
    alert "Deployment of $revision failed before confirmed apply completion; refusing rollback because migration activity is unknown. Inspect the host and fix forward."
    exit "$rollback_refused_status"
  fi
  if [[ "$snapshot_status" != verified ]]; then
    alert "Deployment of $revision failed and automatic rollback was refused: $snapshot_reason. The failed release was left in place; database, backups and migration history were not touched."
    exit "$rollback_refused_status"
  fi

  # Read the live schema history. Any failure here means the schema is unknown, so refuse.
  local applied="$work_dir/applied-migrations.tsv" decision
  if ! read_history >"$applied"
  then
    alert "Deployment of $revision failed and automatic rollback to $snapshot_revision was refused: the live schema history could not be read (unknown schema). The failed release was left in place; data and migration history were not touched."
    exit "$rollback_refused_status"
  fi
  if ! decision="$("${release_compat[@]}" decide --record "$known_good_record" --applied "$applied" 2>&1)"; then
    alert "Deployment of $revision failed and automatic rollback to $snapshot_revision was refused: ${decision#refused: }. The failed release was left in place; data and migration history were not touched."
    exit "$rollback_refused_status"
  fi
  printf '%s\n' "$decision" >&2

  printf 'Restoring known-good source snapshot %s (%s)...\n' "$rollback_dir" "$snapshot_revision" >&2
  if ! remote_script "$remote_app" "$rollback_dir" "$rollback_root" "$deploy_user" "$sentinel_name" "$sentinel_value" "$lock_name" "$lock_token" "$snapshot_digest" "$snapshot_revision" "$fingerprint" "$backend_image" "$frontend_image" <<'REMOTE'
set -Eeuo pipefail
app=$1
rollback=$2
rollback_root=$3
deploy_user=$4
sentinel=$5
sentinel_value=$6
lock_name=$7
lock_token=$8
expected_digest=$9
expected_revision=${10}

[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing rollback from an unexpected or root remote account.' >&2; exit 1; }
[[ -d "$app" && "$(realpath -e -- "$app")" == "$app" ]] || { echo 'Rollback target is not the canonical app path.' >&2; exit 1; }
[[ -f "$app/$sentinel" ]] && [[ "$(<"$app/$sentinel")" == "$sentinel_value" ]] || { echo 'Rollback target sentinel is invalid.' >&2; exit 1; }
[[ -L "$app/$lock_name" && "$(readlink -- "$app/$lock_name")" == "$lock_token" ]] || { echo 'Deployment lock was lost or replaced before rollback.' >&2; exit 1; }
[[ -d "$rollback" && "$(realpath -e -- "$rollback")" == "$rollback" && "$(realpath -e -- "$(dirname "$rollback")")" == "$rollback_root" ]] || { echo 'Rollback snapshot path is invalid.' >&2; exit 1; }
[[ -f "$rollback/$sentinel" ]] && [[ "$(<"$rollback/$sentinel")" == "$sentinel_value" ]] || { echo 'Rollback snapshot sentinel is invalid.' >&2; exit 1; }
digest="$(cd "$rollback" && python3 -I -c "${11}")"
[[ "$digest" == "$expected_digest" ]] || { echo 'Rollback snapshot changed since it was recorded; refusing to restore it.' >&2; exit 1; }
override=$(mktemp)
trap 'rm -f -- "$override"' EXIT
printf 'services:\n' >"$override"
for service in backend frontend; do
  image=${12}
  [[ "$service" == backend ]] || image=${13}
  tag="slimlytics-rollback-$service:${image#sha256:}"
  docker tag "$image" "$tag"
  printf '  %s:\n    image: %s\n' "$service" "$tag" >>"$override"
done
rsync -ac --delete \
  --exclude .env --exclude backups --exclude .git --exclude '.deploy-lock*' \
  --exclude target --exclude node_modules --exclude .svelte-kit --exclude build --exclude dist --exclude /data/geoip \
  --exclude /.prebuilt \
  "$rollback/" "$app/"
cd "$app"
[[ "$(python3 -I -c "${11}")" == "$expected_digest" ]]
# Report the restored release on /health; an unreadable or malformed record reports null instead.
rollback_revision="$(cat .deploy-revision 2>/dev/null || true)"
[[ "$rollback_revision" == "$expected_revision" ]] || { echo 'Restored snapshot does not carry the known-good revision.' >&2; exit 1; }
export SLIMLYTICS_REVISION="$rollback_revision"
compose=(docker compose -f compose.yaml -f compose.proxy.yaml -f "$override")
"${compose[@]}" config -q
"${compose[@]}" up -d --no-build --pull never --no-deps --wait --wait-timeout 240 backend frontend
# rsync replaces docker/Caddyfile with a new inode, but the single-file bind mount keeps the old
# one and admin is off (no reload), so recreate Caddy to pick up routing changes.
"${compose[@]}" up -d --pull never --force-recreate --no-deps --wait --wait-timeout 60 caddy
health="$(curl --retry 10 --retry-delay 2 --retry-all-errors --fail --silent http://127.0.0.1:8540/health)"
[[ "$health" == *"\"revision\":\"$rollback_revision\""* ]] || { echo 'Internal /health does not report the known-good revision after rollback.' >&2; exit 1; }
curl --retry 10 --retry-delay 2 --retry-all-errors --fail --silent http://127.0.0.1:8540/ready >/dev/null
REMOTE
  then
    alert "Deployment of $revision failed and restoring known-good release $snapshot_revision also failed. Production needs manual attention; data and migration history were not touched."
    exit "$exit_code"
  fi

  # Post-rollback checks through the public origin: the known-good revision serves and is ready.
  if ! PUBLIC_URL="$public_url" EXPECTED_REVISION="$snapshot_revision" python3 -I - <<'PY'
import json
import os
import time
import urllib.request

base = os.environ['PUBLIC_URL']
expected = os.environ['EXPECTED_REVISION']
last = 'no attempt'
for attempt in range(10):
    try:
        with urllib.request.urlopen(base + '/health', timeout=15) as response:
            served = json.load(response).get('revision')
        with urllib.request.urlopen(base + '/ready', timeout=15) as response:
            ready = response.status == 200
        if served == expected and ready:
            print(f'Post-rollback check: public origin serves known-good revision {expected} and is ready.')
            raise SystemExit(0)
        last = f'revision {served!r}, ready={ready}'
    except (OSError, ValueError) as error:
        last = str(error)
    time.sleep(2)
raise SystemExit(f'Post-rollback public check failed: {last}')
PY
  then
    alert "Deployment of $revision failed; known-good release $snapshot_revision was restored but failed its public post-rollback checks. Production needs manual attention."
    exit "$exit_code"
  fi
  printf 'Rolled back to known-good release %s. Database and migration history were left untouched; backups remain in %s/backups.\n' "$snapshot_revision" "$remote_app" >&2
  exit "$exit_code"
}
trap rollback ERR
trap 'rollback 129' HUP
trap 'rollback 130' INT
trap 'rollback 143' TERM

printf 'Synchronizing release %s to production...\n' "$short_revision"
rsync -acz --delete-delay \
  --exclude .git --exclude .env --exclude backups --exclude '.deploy-lock*' \
  --exclude target --exclude node_modules --exclude .svelte-kit --exclude build --exclude dist --exclude /data/geoip \
  --exclude .DS_Store --exclude /.prebuilt \
  ./ "$remote_host:$remote_app/"
if [[ -n "$prebuilt" ]]; then
  printf 'Uploading prebuilt release artifacts...\n'
  rsync -az --delete-delay --exclude .DS_Store "$prebuilt/" "$remote_host:$remote_app/.prebuilt/"
fi

# A remote apply that stops early must never pass for a deploy: require its final marker.
# Output goes to a file rather than a pipeline or command substitution, so the ERR trap (and
# its rollback) only ever runs in this shell, never also in an inherited subshell.
apply_marker="slimlytics-apply-complete-$lock_token"
apply_log="$(mktemp)"
remote_script "$remote_app" "$revision" "$deploy_user" "$sentinel_name" "$sentinel_value" "$lock_name" "$lock_token" "${prebuilt:+prebuilt}" "$apply_marker" >"$apply_log" <<'REMOTE'
set -Eeuo pipefail
app=$1
revision=$2
deploy_user=$3
sentinel=$4
sentinel_value=$5
lock_name=$6
lock_token=$7
mode=${8:-}
apply_marker=$9

[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing deployment from an unexpected or root remote account.' >&2; exit 1; }
[[ -d "$app" && "$(realpath -e -- "$app")" == "$app" ]] || { echo 'Deployment target is not the canonical app path.' >&2; exit 1; }
[[ -f "$app/$sentinel" ]] && [[ "$(<"$app/$sentinel")" == "$sentinel_value" ]] || { echo 'Deployment target sentinel is invalid.' >&2; exit 1; }
[[ -L "$app/$lock_name" && "$(readlink -- "$app/$lock_name")" == "$lock_token" ]] || { echo 'Deployment lock was lost or replaced before Compose application.' >&2; exit 1; }
cd "$app"
printf '%s\n' "$revision" > .deploy-revision
# /health reports this, so smoke checks can prove which release is serving.
export SLIMLYTICS_REVISION="$revision"
printf 'SLIMLYTICS_REVISION=%s\n' "$revision" > .deploy-revision.env
# Refresh the monthly GeoIP database; a download failure must not block the release.
./scripts/update-geoip.sh || echo 'Warning: GeoIP update failed; continuing with the existing database.' >&2
compose=(docker compose -f compose.yaml -f compose.proxy.yaml)
# Prebuilt releases only package CI-built artifacts into images instead of compiling here.
[[ "$mode" != prebuilt ]] || compose+=(-f compose.prebuilt.yaml)
# rsync replaces docker/Caddyfile with a new inode, but the single-file bind mount keeps the old
# one and admin is off (no reload), so Caddy is recreated only when its routing changed.
running_caddyfile="$("${compose[@]}" exec -T caddy sha256sum /etc/caddy/Caddyfile </dev/null 2>/dev/null | cut -d' ' -f1 || true)"
"${compose[@]}" config -q
"${compose[@]}" up -d --build --remove-orphans --wait --wait-timeout 240
if [[ "$running_caddyfile" != "$(sha256sum docker/Caddyfile | cut -d' ' -f1)" ]]; then
  "${compose[@]}" up -d --force-recreate --no-deps --wait --wait-timeout 60 caddy
fi
"${compose[@]}" ps
printf '%s\n' "$apply_marker"
REMOTE
cat "$apply_log"
apply_complete=false
grep -qxF "$apply_marker" "$apply_log" && apply_complete=true
rm -f "$apply_log"
$apply_complete || {
  printf 'Remote Compose apply did not run to completion.\n' >&2
  false
}

remote_script <<'REMOTE'
set -Eeuo pipefail
curl --retry 10 --retry-delay 1 --retry-all-errors --fail --silent http://127.0.0.1:8540/health >/dev/null
curl --retry 10 --retry-delay 1 --retry-all-errors --fail --silent http://127.0.0.1:8540/ready >/dev/null
REMOTE

printf 'Verifying public health, redirect, exact API contract, and Scalar CSS...\n'
PUBLIC_URL="$public_url" EXPECTED_REVISION="$revision" EXPECTED_SCALAR_ASSETS_JSON="$expected_scalar_assets_json" python3 - <<'PY'
import hashlib
import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

base = os.environ['PUBLIC_URL']
expected_contract = json.loads(Path('docs/openapi.json').read_text())
expected_scalar_assets = json.loads(os.environ['EXPECTED_SCALAR_ASSETS_JSON'])
expected_scalar_digests = {asset['sha256'] for asset in expected_scalar_assets}

def require(condition, message):
    if not condition:
        raise RuntimeError(message)

for endpoint in ('/health', '/ready'):
    with urllib.request.urlopen(base + endpoint, timeout=30) as response:
        require(response.status == 200, f'{endpoint} returned {response.status}')
        if endpoint == '/health':
            deployed_revision = json.load(response).get('revision')
            require(
                deployed_revision == os.environ['EXPECTED_REVISION'],
                f'/health reports revision {deployed_revision!r}, expected {os.environ["EXPECTED_REVISION"]}',
            )

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

try:
    urllib.request.build_opener(NoRedirect).open(base + '/api/docs', timeout=30)
except urllib.error.HTTPError as error:
    require(error.code == 307, f'/api/docs returned {error.code}, expected 307')
    location = error.headers.get('Location')
    require(location is not None, '/api/docs redirect omitted Location')
    require(urllib.parse.urljoin(base, location) == base + '/docs/api', f'Unexpected redirect: {location}')
else:
    raise RuntimeError('/api/docs did not return a redirect')

for endpoint in ('/.well-known/oauth-authorization-server', '/.well-known/oauth-protected-resource/api/mcp'):
    with urllib.request.urlopen(base + endpoint, timeout=30) as response:
        require(response.status == 200, f'{endpoint} returned {response.status}')
        require(
            response.headers.get_content_type() == 'application/json',
            f'{endpoint} is not routed to the backend (got {response.headers.get_content_type()})',
        )

with urllib.request.urlopen(base + '/api/openapi.json', timeout=30) as response:
    deployed_contract = json.load(response)
require(deployed_contract == expected_contract, 'Deployed OpenAPI contract differs from release artifact')

with urllib.request.urlopen(base + '/docs/api', timeout=30) as response:
    html = response.read().decode()
hrefs = re.findall(r'<link[^>]+href="([^"]+\.css)"', html)
require(bool(hrefs), 'No CSS assets linked from API docs')
deployed_css_digests = set()
for href in hrefs:
    url = urllib.parse.urljoin(base + '/docs/api', href)
    with urllib.request.urlopen(url, timeout=30) as response:
        css_bytes = response.read()
    deployed_css_digests.add(hashlib.sha256(css_bytes).hexdigest())
require(
    bool(expected_scalar_digests & deployed_css_digests),
    'The exact route-associated Scalar CSS asset from this release is not linked by the deployed page'
)
print(f'Verified exact OpenAPI contract and Scalar CSS digest in {len(hrefs)} deployed stylesheet(s).')
PY

trap - ERR HUP INT TERM

# Every check passed: record this release as an immutable known-good rollback target together
# with its exact migration set. An existing record must be byte-identical; it is never replaced.
printf 'Recording known-good release %s...\n' "$short_revision"
record_ok=false
if remote_script "$remote_app" "$lock_name" "$lock_token" "$fingerprint" >"$work_dir/artifacts" <<'REMOTE'
set -Eeuo pipefail
cd "$1"
[[ "$(readlink -- "$2")" == "$3" && "$(id -un)" == slimdeploy && "$(id -u)" -ne 0 ]]
digest=$(python3 -I -c "$4")
printf '%s' "$digest"
for service in backend frontend; do
  container=$(docker compose -f compose.yaml -f compose.proxy.yaml ps -q "$service")
  image=$(docker inspect --format '{{.Image}}' "$container")
  [[ "$image" =~ ^sha256:[a-f0-9]{64}$ ]]
  docker tag "$image" "slimlytics-rollback-$service:${image#sha256:}"
  printf ' %s' "$image"
done
printf '\n'
REMOTE
then
  read -r digest backend frontend <"$work_dir/artifacts" || digest=''
else
  digest=''
fi
if [[ "$digest" =~ ^[a-f0-9]{64}$ ]] &&
  "${release_compat[@]}" record --artifacts "$digest" "$backend" "$frontend" --revision "$revision" --migrations "$repo_root/migrations" >"$work_dir/record.json" &&
  read_history >"$work_dir/current.tsv" &&
  "${release_compat[@]}" decide --record "$work_dir/record.json" --applied "$work_dir/current.tsv" &&
  remote_script "$known_good_root" "$revision" "$deploy_user" "$(<"$work_dir/record.json")" "$remote_app/$lock_name" "$lock_token" <<'REMOTE'
set -Eeuo pipefail
root=$1
revision=$2
deploy_user=$3
record=$4
[[ "$(readlink -- "$5")" == "$6" ]]
[[ "$(id -un)" == "$deploy_user" && "$(id -u)" -ne 0 ]] || { echo 'Refusing to record from an unexpected or root remote account.' >&2; exit 1; }
[[ -d "$root" && "$(realpath -e -- "$root")" == "$root" ]] || { echo 'Invalid known-good record root.' >&2; exit 1; }
target="$root/$revision.json"
[[ ! -L "$target" ]]
if [[ -e "$target" ]]; then
  [[ -f "$target" && -O "$target" ]]
  python3 -I -c 'import os, stat, sys; sys.exit(stat.S_IMODE(os.lstat(sys.argv[1]).st_mode) != 0o444)' "$target"
  [[ "$(<"$target")" == "$record" ]] || { echo "Existing known-good record for $revision differs; refusing to replace it." >&2; exit 1; }
  exit 0
fi
tmp="$(mktemp "$root/.record.XXXXXX")"
printf '%s\n' "$record" >"$tmp"
chmod 0444 "$tmp"
# A hard link never overwrites an existing name, so a record is written once.
ln -- "$tmp" "$target"
rm -f -- "$tmp"
REMOTE
then
  record_ok=true
fi

release_lock
rm -rf -- "$work_dir"
trap - EXIT
if ! $record_ok; then
  alert "Release $revision is live and verified, but its known-good record could not be written; it will not be offered as a rollback target."
  exit 1
fi
printf 'Deployed %s successfully to %s\n' "$short_revision" "$public_url"
printf 'Run the authenticated smoke: gh workflow run deployment-smoke.yml -f revision=%s\n' "$revision"
