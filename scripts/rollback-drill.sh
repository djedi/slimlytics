#!/usr/bin/env bash
# Disposable end-to-end drill for scripts/deploy-production.sh rollback safety (issue #136).
#
# Runs the real deploy script against throwaway local infrastructure: a temporary git origin,
# a local directory standing in for the production host (reached through an ssh shim), a Docker
# Compose shim that emulates SQLx forward-only migrations, and a self-signed HTTPS server standing
# in for the public origin. Nothing leaves this machine and every credential is random.
#
# Scenarios:
#   1. First deploy passes every check and writes an immutable known-good record.
#   2. A code-only release fails its public smoke -> compatible -> restored, post-rollback checks pass.
#   3. A release that applied a migration fails smoke -> rollback refused, ALERT + webhook, exit 75,
#      schema history and the failed release left untouched.
#   4. A good release re-establishes known-good; its record is then tampered with -> the next failed
#      release has an unknown rollback target and is refused.
#
# Usage: scripts/rollback-drill.sh   (requires bash, git, rsync, python3, openssl)
set -Eeuo pipefail

unset RSYNC_RSH GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
export NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
source_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
for command in git rsync python3 openssl; do
  command -v "$command" >/dev/null || { printf 'rollback drill needs %s\n' "$command" >&2; exit 1; }
done

drill="$(python3 -I -c 'import os, sys, tempfile; print(os.path.realpath(tempfile.mkdtemp(prefix="slim-rollback-drill.")))')"
server_pid=''
cleanup() {
  [[ -z "$server_pid" ]] || kill "$server_pid" 2>/dev/null || true
  chmod -R u+w "$drill" 2>/dev/null || true
  rm -rf -- "$drill"
}
trap cleanup EXIT

shims="$drill/shims"
state="$drill/state"
repo="$drill/repo"
origin="$drill/origin.git"
apps="$drill/srv/apps"
app="$apps/slimlytics"
prebuilt="$drill/prebuilt"
mkdir -p "$shims" "$state" "$repo" "$app" "$apps/.slimlytics-releases" "$prebuilt"
: >"$state/applied.tsv"
: >"$state/broken"
: >"$state/served"
: >"$state/alerts.jsonl"

pass=0
fail() { printf 'DRILL FAILED: %s\n' "$*" >&2; [[ ! -f "$drill/last.log" ]] || sed 's/^/  | /' "$drill/last.log" >&2; exit 1; }
ok() { pass=$((pass + 1)); printf '  ok - %s\n' "$*"; }

# ---------------------------------------------------------------------------------------------
# Shims: the "remote host" is a local directory; docker/curl emulate the production stack.
# ---------------------------------------------------------------------------------------------
cat >"$shims/ssh" <<'SH'
#!/usr/bin/env bash
# Drop ssh options and the host, then run the remote command locally as the drill "host".
while (($#)); do
  case "$1" in
    -o|-l|-p|-i|-F) shift 2 ;;
    -*) shift ;;
    *) shift; break ;;
  esac
done
exec bash -c "$*"
SH
cat >"$shims/id" <<'SH'
#!/usr/bin/env bash
case "${1:-}" in
  -un) echo slimdeploy ;;
  -u) echo 4242 ;;
  *) exec /usr/bin/id "$@" ;;
esac
SH
cat >"$shims/curl" <<SH
#!/usr/bin/env bash
# Internal listener (127.0.0.1:8540) of the emulated stack; anything else is refused.
for argument in "\$@"; do
  case "\$argument" in
    http://127.0.0.1:8540/health) printf '{"status":"ok","revision":"%s"}' "\$(cat '$state/served')"; exit 0 ;;
    http://127.0.0.1:8540/ready) exit 0 ;;
  esac
done
echo "drill curl shim: unexpected request \$*" >&2
exit 7
SH
cat >"$shims/docker" <<PY
#!/usr/bin/env python3
"""Docker Compose emulation: SQLx-style forward-only migrations and a served revision."""
import hashlib, os, re, sys
from pathlib import Path
state = Path('$state')
args = sys.argv[1:]
applied_path = state / 'applied.tsv'

def applied():
    rows = {}
    for line in applied_path.read_text().splitlines():
        version, success, checksum = line.split('\t')
        rows[int(version)] = checksum
    return rows

if args[0] == 'inspect':
    revision = (state / 'served').read_text()
    print('sha256:' + hashlib.sha256((revision + args[-1]).encode()).hexdigest())
    sys.exit(0)
if args[0] == 'tag':
    sys.exit(0)
if args[0] == 'image':
    sys.exit(0)
if 'ps' in args and '-q' in args:
    print(args[-1])
    sys.exit(0)
if args[:1] != ['compose']:
    sys.exit('drill docker shim: only compose is emulated')
if 'config' in args or 'ps' in args:
    sys.exit(0)
if 'exec' in args:
    service = args[args.index('-T') + 1]
    rest = ' '.join(args[args.index('-T') + 2:])
    if service == 'db' and 'psql' in rest:
        sys.stdin.read()
        sys.stdout.write(applied_path.read_text())
        sys.exit(0)
    if service == 'db' and 'pg_dump' in rest:
        print('-- drill dump')
        sys.exit(0)
    if service == 'db':
        sys.stdout.write('drill')
        sys.exit(0)
    sys.exit(1)
if 'up' in args:
    if args[-1] == 'caddy':
        sys.exit(0)
    if '--no-build' in args:
        override = Path(args[args.index('up') - 1]).read_text()
        for service in ['backend', 'frontend']:
            assert hashlib.sha256((os.environ['SLIMLYTICS_REVISION'] + service).encode()).hexdigest() in override
        (state / 'pinned').touch()
    shipped = {}
    for path in sorted(Path('migrations').glob('*.sql')):
        shipped[int(re.match(r'([0-9]+)_', path.name).group(1))] = hashlib.sha384(path.read_bytes()).hexdigest()
    current = applied()
    for version, checksum in current.items():
        if version not in shipped:
            sys.exit(f'migration {version} was previously applied but is missing in the resolved migrations')
        if shipped[version] != checksum:
            sys.exit(f'migration {version} was previously applied but has been modified')
    with applied_path.open('a') as out:
        for version in sorted(set(shipped) - set(current)):
            out.write(f'{version}\tt\t{shipped[version]}\n')
    (state / 'served').write_text(os.environ.get('SLIMLYTICS_REVISION', ''))
    sys.exit(0)
sys.exit(f'drill docker shim: unsupported {args}')
PY
for tool in make npm node; do
  command -v "$tool" >/dev/null || printf '#!/bin/sh\necho "drill: %s must not run" >&2\nexit 99\n' "$tool" >"$shims/$tool"
done
# GNU coreutils equivalents where the platform lacks them (macOS).
sha384sum --version >/dev/null 2>&1 || printf '#!/bin/sh\nexec shasum -a 384 "$@"\n' >"$shims/sha384sum"
sha256sum --version >/dev/null 2>&1 || printf '#!/bin/sh\nexec shasum -a 256 "$@"\n' >"$shims/sha256sum"
realpath -e / >/dev/null 2>&1 || cat >"$shims/realpath" <<'PY'
#!/usr/bin/env python3
import os, sys
paths = [a for a in sys.argv[1:] if a not in ('-e', '--')]
for path in paths:
    if not os.path.exists(path):
        sys.exit(1)
    print(os.path.realpath(path))
PY
chmod +x "$shims"/*

# ---------------------------------------------------------------------------------------------
# Public origin stand-in (HTTPS with a throwaway self-signed certificate) and alert webhook.
# ---------------------------------------------------------------------------------------------
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost \
  -addext subjectAltName=DNS:localhost -keyout "$drill/key.pem" -out "$drill/cert.pem" >/dev/null 2>&1
printf 'body{color:#%s}\n' "$(openssl rand -hex 3)" >"$drill/scalar.css"
cat >"$drill/server.py" <<'PY'
import http.server, json, ssl, sys
from pathlib import Path
state, repo, css, cert, key = (Path(p) for p in sys.argv[1:6])

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def send(self, status, body=b'', kind='application/json', headers=()):
        self.send_response(status)
        self.send_header('Content-Type', kind)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        served = (state / 'served').read_text().strip()
        broken = served and served in (state / 'broken').read_text().split()
        if self.path == '/health':
            return self.send(200, json.dumps({'status': 'ok', 'revision': served or None}).encode())
        if self.path == '/ready':
            return self.send(503 if broken else 200, b'{}')
        if self.path == '/api/docs':
            return self.send(307, headers=[('Location', '/docs/api')])
        if self.path.startswith('/.well-known/'):
            return self.send(200, b'{}')
        if self.path == '/api/openapi.json':
            return self.send(200, (repo / 'docs/openapi.json').read_bytes())
        if self.path == '/docs/api':
            return self.send(200, b'<link rel="stylesheet" href="/assets/scalar.css">', 'text/html')
        if self.path == '/assets/scalar.css':
            return self.send(200, css.read_bytes(), 'text/css')
        self.send(404)
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        if self.path == '/alert':
            with (state / 'alerts.jsonl').open('ab') as out:
                out.write(body + b'\n')
            return self.send(204)
        self.send(404)

server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(cert, key)
server.socket = context.wrap_socket(server.socket, server_side=True)
(state / 'port').write_text(str(server.server_address[1]))
server.serve_forever()
PY
python3 -I "$drill/server.py" "$state" "$repo" "$drill/scalar.css" "$drill/cert.pem" "$drill/key.pem" &
server_pid=$!
for _ in $(seq 50); do [[ -s "$state/port" ]] && break; sleep 0.1; done
[[ -s "$state/port" ]] || fail 'public origin stand-in did not start'
port="$(<"$state/port")"

# ---------------------------------------------------------------------------------------------
# Release repository, prebuilt artifacts and the seeded "production" host.
# ---------------------------------------------------------------------------------------------
git init -q --bare "$origin"
git -C "$repo" init -q -b main
git -C "$repo" config user.name 'Rollback Drill'
git -C "$repo" config user.email 'drill@example.invalid'
git -C "$repo" remote add origin "$origin"
mkdir -p "$repo/scripts" "$repo/docs" "$repo/migrations" "$repo/docker"
cp "$source_root/scripts/deploy-production.sh" "$source_root/scripts/release_compat.py" "$repo/scripts/"
printf 'slimlytics-production-v1' >"$repo/.slimlytics-deployment"
printf '{"openapi":"3.1.0","info":{"title":"drill-%s","version":"1"}}\n' "$(openssl rand -hex 4)" >"$repo/docs/openapi.json"
printf 'services: {}\n' >"$repo/compose.yaml"
cp "$repo/compose.yaml" "$repo/compose.proxy.yaml"
cp "$repo/compose.yaml" "$repo/compose.prebuilt.yaml"
printf ':80\n' >"$repo/docker/Caddyfile"
printf '#!/usr/bin/env bash\nset -e\nmkdir -p backups\nprintf "drill backup\\n" >"$(mktemp backups/drill.XXXXXX)"\n' >"$repo/scripts/backup.sh"
printf '#!/usr/bin/env bash\nexit 1\n' >"$repo/scripts/update-geoip.sh"
chmod +x "$repo/scripts/"*.sh
printf '.env\nbackups/\n' >"$repo/.gitignore"
add_migration() {
  printf -- '-- drill %s\nSELECT %s;\n' "$(openssl rand -hex 8)" "$1" >"$repo/migrations/$(printf '%04d' "$1")_drill_$1.sql"
}
add_migration 1
add_migration 2

mkdir -p "$prebuilt/backend" "$prebuilt/frontend/build"
touch "$prebuilt/backend/slimlytics-backend" "$prebuilt/backend/Dockerfile" "$prebuilt/frontend/Dockerfile"
printf '[{"sha256":"%s"}]\n' "$(python3 -I -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$drill/scalar.css")" >"$prebuilt/scalar-assets.json"

cp "$repo/.slimlytics-deployment" "$repo/compose.yaml" "$repo/compose.proxy.yaml" "$app/"
mkdir -p "$app/scripts"
cp "$repo/scripts/backup.sh" "$repo/scripts/update-geoip.sh" "$app/scripts/"
printf 'POSTGRES_PASSWORD=%s\n' "$(openssl rand -hex 24)" >"$app/.env"

release() {
  printf -- '// %s\n' "$1" >"$repo/release-note.txt"
  git -C "$repo" add -A
  git -C "$repo" commit -q -m "$1"
  git -C "$repo" push -q origin main
  git -C "$repo" rev-parse HEAD
}

deploy() {
  local status=0
  (
    cd "$repo"
    PATH="$shims:$PATH" \
      SSL_CERT_FILE="$drill/cert.pem" \
      SLIMLYTICS_DEPLOY_HOST=slimdeploy@drill.invalid \
      SLIMLYTICS_DEPLOY_PATH="$app" \
      SLIMLYTICS_PUBLIC_URL="https://localhost:$port" \
      SLIMLYTICS_DEPLOY_ALERT_WEBHOOK="https://localhost:$port/alert" \
      bash scripts/deploy-production.sh --skip-checks --prebuilt "$prebuilt"
  ) >"$drill/last.log" 2>&1 || status=$?
  printf '%s' "$status"
}

applied_versions() { cut -f1 "$state/applied.tsv" | paste -sd, -; }
known_good="$apps/.slimlytics-known-good"

# 1 -------------------------------------------------------------------------------------------
printf 'Scenario 1: first release passes and is recorded as known-good\n'
rev_a="$(release 'release A')"
status="$(deploy)"
[[ "$status" == 0 ]] || fail "release A exited $status"
ok 'release A deployed'
[[ "$(<"$state/served")" == "$rev_a" ]] || fail 'release A is not served'
[[ -f "$known_good/$rev_a.json" && ! -w "$known_good/$rev_a.json" ]] || fail 'release A has no read-only known-good record'
grep -q '"schemaHead": 2' "$known_good/$rev_a.json" || fail 'known-good record lacks migration head 2'
ok 'immutable known-good record written with migration compatibility'
[[ ! -L "$app/.deploy-lock" ]] || fail 'deployment lock left behind'

# 2 -------------------------------------------------------------------------------------------
printf 'Scenario 2: code-only release fails smoke and is rolled back safely\n'
rev_b="$(release 'release B (broken, no migration)')"
printf '%s\n' "$rev_b" >>"$state/broken"
backups_before="$(ls "$app/backups" | wc -l)"
status="$(deploy)"
[[ "$status" != 0 && "$status" != 75 ]] || fail "release B exited $status, expected a failing non-refusal status"
grep -q "compatible: database schema matches known-good release $rev_a" "$drill/last.log" || fail 'no compatibility decision'
grep -q "Post-rollback check: public origin serves known-good revision $rev_a" "$drill/last.log" || fail 'no public post-rollback check'
[[ -f "$state/pinned" ]] || fail 'rollback rebuilt rather than using immutable images'
ok 'failed smoke triggered a compatible rollback'
[[ "$(<"$state/served")" == "$rev_a" && "$(<"$app/.deploy-revision")" == "$rev_a" ]] || fail 'release A not restored'
[[ "$(applied_versions)" == 1,2 ]] || fail "schema history changed: $(applied_versions)"
(( $(ls "$app/backups" | wc -l) == backups_before + 1 )) || fail 'backups were removed or not taken'
[[ ! -s "$state/alerts.jsonl" ]] || fail 'safe rollback should not alert'
ok 'known-good release restored; data, backups and migration history untouched'

# 3 -------------------------------------------------------------------------------------------
printf 'Scenario 3: release that applied a migration fails smoke; rollback is refused\n'
add_migration 3
rev_c="$(release 'release C (broken, migration 3)')"
printf '%s\n' "$rev_c" >>"$state/broken"
status="$(deploy)"
[[ "$status" == 75 ]] || fail "release C exited $status, expected 75"
grep -q "ALERT: .*refused: database has migration 3, which is not in the known-good release" "$drill/last.log" || fail 'no refusal alert'
ok 'incompatible schema refused with exit 75 and an ALERT'
[[ "$(<"$state/served")" == "$rev_c" && "$(<"$app/.deploy-revision")" == "$rev_c" ]] || fail 'failed release was replaced despite refusal'
[[ "$(applied_versions)" == 1,2,3 ]] || fail "migration history was reverted: $(applied_versions)"
ok 'failed release left in place; migration 3 not reverted'
python3 -I - "$state/alerts.jsonl" "$rev_c" "$rev_a" "$app/.env" <<'PY' || fail 'webhook alert missing or malformed'
import json, sys
lines = open(sys.argv[1]).read().splitlines()
assert len(lines) == 1, lines
alert = json.loads(lines[0])
assert alert['event'] == 'slimlytics.deploy.rollback'
assert alert['failedRevision'] == sys.argv[2] and alert['knownGoodRevision'] == sys.argv[3]
secret = open(sys.argv[4]).read().split('=', 1)[1].strip()
assert secret not in lines[0]
PY
ok 'webhook alert carries revisions and no secrets'
[[ ! -L "$app/.deploy-lock" ]] || fail 'deployment lock left behind after refusal'

# 4 -------------------------------------------------------------------------------------------
printf 'Scenario 4: tampered known-good record makes the rollback target unknown\n'
rev_d="$(release 'release D (fixed, migration 3)')"
status="$(deploy)"
[[ "$status" == 0 && -f "$known_good/$rev_d.json" ]] || fail "release D exited $status"
ok 'fixed release D deployed and recorded'
chmod u+w "$known_good/$rev_d.json"
rev_w="$(release 'broken with writable record')"
printf '%s\n' "$rev_w" >>"$state/broken"
status="$(deploy)"
[[ "$status" == 75 && "$(<"$state/served")" == "$rev_w" ]] || fail 'writable rollback metadata trusted'
ok 'writable known-good record refused'
chmod 0444 "$known_good/$rev_d.json"
rev_d="$(release 'verified replacement')"
[[ "$(deploy)" == 0 ]] || fail 'replacement promotion failed'
chmod u+w "$known_good/$rev_d.json"
sed -i.bak 's/"schemaHead": 3/"schemaHead": 4/; s/"version": 3/"version": 4/' "$known_good/$rev_d.json"
chmod 0444 "$known_good/$rev_d.json"
rm -f "$known_good/$rev_d.json.bak"
rev_e="$(release 'release E (broken)')"
printf '%s\n' "$rev_e" >>"$state/broken"
status="$(deploy)"
[[ "$status" == 75 ]] || fail "release E exited $status, expected 75"
grep -q 'ALERT: .*automatic rollback was refused: snapshot has migration 3, which is not in the known-good release' "$drill/last.log" || fail 'no unknown-target alert'
[[ "$(<"$state/served")" == "$rev_e" && "$(applied_versions)" == 1,2,3 ]] || fail 'state changed after refusal'
ok 'unverifiable rollback target refused; nothing reverted'

printf 'Rollback drill passed: %d checks.\n' "$pass"
