# External availability monitoring

`scripts/availability-probe.mjs` is a dependency-free synthetic probe (Node 20 or later). Run it **outside** the
Slimlytics host, for example on another VPS, a home server or a separate scheduler, so it keeps
reporting when the deployment, its Docker daemon or its network is down. It complements the
in-app checks in [OPERATIONS.md](OPERATIONS.md#health) and the authenticated browser smoke in
[E2E.md](E2E.md#deployment-smoke-checks). It does not replace either of them.

## What it checks

Each run makes four checks in parallel. They report separately so an alert names what broke:

| Component | Request | Fails when |
|---|---|---|
| `frontend` | `GET /app` | missing SvelteKit HTML shell or not 200 (Caddy or SvelteKit down) |
| `api` | `GET /health`, then `GET /ready` | API process down or PostgreSQL unreachable |
| `ingestion` | `GET /api/collect/{write_key}` (read-only handshake, stores nothing) | collect path down or the probe site's write key rejected |
| `freshness` | `GET /api/sites/{id}/collection-health` using a read-only API token | last acceptance (`lastAcceptedAt`) older than `PROBE_STALE_MINUTES`, or no events |

A `freshness` failure while `api` and `ingestion` pass means the data is stale but the services are
up. Typical causes are a stuck pipeline or a tracker missing from the monitored site. `ingestion`
and `freshness` are optional: if their credentials aren't set, they report `SKIP`.

Every request has a timeout (`PROBE_TIMEOUT_MS`). A hung endpoint counts as a failure, so the run
doesn't stall. The probe never writes analytics data. It sends the bearer token only to collection health and the key only in the collect path.
Protect or redact proxy access logs. Redirects are rejected. The handshake does not prove POST
persistence, and the shell check does not execute JavaScript. Freshness uses aggregate metadata,
not visitor records; it measures tracker acceptance, not downstream reporting lag.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `PROBE_BASE_URL` | required | Public origin. Must be HTTPS; plain HTTP is accepted only on loopback |
| `PROBE_API_BASE_URL` | base URL | Origin of the API if it is served elsewhere |
| `PROBE_WRITE_KEY` | unset | Write key of a site to check ingestion |
| `PROBE_SITE_ID` + `PROBE_API_TOKEN` | unset | Site to check for freshness, plus an API token with only `sites:read` |
| `PROBE_STALE_MINUTES` | `60` | Maximum age of the last acceptance (`lastAcceptedAt`) |
| `PROBE_TIMEOUT_MS` | `10000` | Timeout for each request |
| `PROBE_FAILURE_THRESHOLD` | `3` | Consecutive failed runs before a component alerts |
| `PROBE_STATE_FILE` | unset | JSON file that stores failure counts between runs. Without it, every run starts fresh |
| `PROBE_ALERT_WEBHOOK` | unset | HTTPS JSON receiver for `POST {"text","kind","component"}`; requires state file |

Use a dedicated site with regular synthetic traffic from a separate source for freshness. Don't use
an admin token: create a token with only `sites:read` on a dedicated viewer account from account settings, and store
it in the scheduler's secret store.

Exit codes: `0` means all checks passed, `1` means at least one component is failing, and `2`
means configuration, state I/O or alert delivery failed. Monitor scheduler failures separately.
A failed webhook transition retries on the next matching observation; timeouts may cause duplicate
notifications. A skipped component cannot trigger recovery.

## Alerting behaviour

- A component sends **one** failure alert after `PROBE_FAILURE_THRESHOLD` consecutive failed
  runs. It doesn't alert again while it stays down.
- When an alerted component passes again, the probe sends **one** `RECOVERED` message that includes
  when the failure started.
- Failures that end before reaching the threshold send no alert and no recovery.

Use the state file to make the probe schedulable on its own: each run is a fresh process, and failure counts and alert status carry over between runs.

## Failure drill

```sh
make probe-drill    # or: node scripts/availability-probe.mjs --drill
```

The drill starts a local fake deployment with random credentials. It breaks each component in
turn and checks three things for each one: the probe alerts exactly at the threshold, only that
component fails, and a recovery follows. It contacts no real deployment. Run it after you change the
probe, and run it once on each new monitoring host. The drill runs the same code and Node version
as the scheduled probe on that host.

## Install it on a host outside the deployment

```sh
sudo useradd --system --home /var/lib/slimlytics-probe --create-home slimprobe
sudo chmod 0700 /var/lib/slimlytics-probe
sudo install -m 0755 scripts/availability-probe.mjs /usr/local/lib/slimlytics-availability-probe.mjs
sudo -u slimprobe node /usr/local/lib/slimlytics-availability-probe.mjs --drill
sudo install -m 0600 -o slimprobe /dev/null /etc/slimlytics-probe.env   # then add PROBE_* lines
```

Set PROBE_BASE_URL to the public HTTPS origin (no path). For all four checks set PROBE_WRITE_KEY,
PROBE_SITE_ID and PROBE_API_TOKEN for the same site. Set PROBE_ALERT_WEBHOOK for remote delivery;
otherwise alerts go to stdout. Choose one scheduler per private state file. Verify the Node path.

### systemd timer (every 2 minutes)

```ini
# /etc/systemd/system/slimlytics-probe.service
[Service]
Type=oneshot
User=slimprobe
EnvironmentFile=/etc/slimlytics-probe.env
Environment=PROBE_STATE_FILE=/var/lib/slimlytics-probe/state.json
ExecStart=/usr/bin/node /usr/local/lib/slimlytics-availability-probe.mjs
SuccessExitStatus=1

# /etc/systemd/system/slimlytics-probe.timer
[Timer]
OnBootSec=1min
OnUnitActiveSec=2min
[Install]
WantedBy=timers.target
```

Enable the timer with `sudo systemctl enable --now slimlytics-probe.timer`. To view the probe's
output, run `journalctl -u slimlytics-probe`.

### cron

```cron
# slimprobe user's crontab; use shell-quoted assignments in the trusted env file
*/2 * * * * set -a; . /etc/slimlytics-probe.env && PROBE_STATE_FILE=/var/lib/slimlytics-probe/state.json flock -n /var/lib/slimlytics-probe/run.lock /usr/bin/node /usr/local/lib/slimlytics-availability-probe.mjs
```

A probe on the same machine as the app can't report a host outage. With 2-minute runs and the
default threshold of 3, the probe alerts within about 6 to 8 minutes of a failure. It also doesn't
replace the disk, backup-age and PostgreSQL size checks listed in OPERATIONS.md.
