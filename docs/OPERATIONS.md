# Operations

## Health

- `GET /health` proves the API process is running.
- `GET /ready` proves required dependencies, including PostgreSQL, are available.
- Monitor these, the dashboard, ingestion and data freshness from outside the host with the synthetic probe in [MONITORING.md](MONITORING.md).

Monitor readiness and alert when collection stops receiving events for an expected active site.

### Dashboard states (All sites)

The `/app` dashboard never treats a failed request as an empty workspace:

| What you see | Meaning | What to do |
| --- | --- | --- |
| Grey skeleton cards | The site list is still loading. | Wait. |
| "We couldn’t load your sites: …" with **Retry** | The API or network failed (e.g. #131's `Illegal invocation`). | Click **Retry**; the page also retries on its 15-second refresh and on focus, so it recovers without a reload. |
| The same alert plus "Showing data from <time>" | The last successful list for the **same account, date range and traffic view** is shown. It is kept in memory only, never in browser storage, and dropped on sign-out or session expiry. | Retry when the API is back. |
| "Your session expired" with **Sign in again** | The API returned 401 after a token refresh. No cached data is shown. | Sign in. |
| "No sites yet" onboarding | The API answered successfully with zero sites. | Add a site. |
| "No visits recorded on any site in this period" | Sites exist and their stats loaded, but none had traffic: usually the tracker isn't installed. | Follow [tracking setup](/docs#tracking-setup). |

A deep link (`/app/{siteId}`) whose site list failed shows the failure instead of "site not found" and opens the site once a retry succeeds.

## Backups

Run:

```bash
./scripts/backup.sh
```

Copy backups off the application host. A backup sitting beside the database is an unusually optimistic disaster-recovery strategy.

Backups are created with owner-only permissions, written to a temporary file, gzip-checked, and atomically renamed only after success. Set `BACKUP_DIR` to place them outside the checkout. Retain at least seven daily and four weekly off-host copies, adjusted for your recovery requirements.

Test restore regularly against a disposable database:

```bash
./scripts/restore.sh backups/slimlytics-TIMESTAMP.sql.gz
```

The restore command requires an explicit `RESTORE` confirmation, makes a mandatory pre-restore backup, stops the API to prevent concurrent writes, and uses one PostgreSQL transaction. It restarts the API and verifies `/ready`; if restore fails, the transaction rolls back and the API is restarted. Keep the printed pre-restore backup as the rollback point.

## Public TLS deployment

The base Compose file binds Caddy to `127.0.0.1:8080`. Use it locally or behind an existing TLS proxy. For direct public hosting, set `SLIMLYTICS_DOMAIN` and `ACME_EMAIL`, point DNS to the server, open ports 80/443, and use:

```bash
docker compose -f compose.yaml -f compose.production.yaml up -d --build
```

Verify DNS first, then check HTTPS, `/health`, `/ready`, registration/login, and one collection request. Caddy certificate state persists in named volumes. Never publish the base plaintext listener on an Internet-facing interface.

When an existing Dockerized Caddy instance terminates TLS, attach Slimlytics' internal Caddy to that proxy's Docker network instead of exposing a public plaintext port:

```bash
PROXY_NETWORK=caddy_default docker compose \
  -f compose.yaml -f compose.proxy.yaml up -d --build
```

Set `SLIMLYTICS_DOMAIN` to the public hostname, then point the external proxy at the stable `slimlytics-upstream:80` network alias. The overlay configures the backend and SvelteKit public origins and enables trusted-proxy handling. Keep `BIND_ADDRESS=127.0.0.1` so the optional host listener remains local-only.

## Upgrades

For the managed `slimlytics.com` deployment, commit and push a clean `main` branch, then run:

```bash
make deploy
```

The deployment script connects through a dedicated `slimdeploy` SSH account, not root. The canonical production directory must contain a tracked `.slimlytics-deployment` sentinel whose content is `slimlytics-production-v1`; both conditions are checked before any recursive synchronization. The deploy user needs source ownership, Docker access, write access to `backups/` and the sibling `.slimlytics-releases/` snapshot and `.slimlytics-known-good/` record directories, and group-read access to the root-owned `.env` (`0640`). Do not weaken the path or sentinel checks to accommodate another deployment layout—set the documented environment overrides and prepare that target deliberately.

The deployment script runs local gates with a lockfile-pinned Redocly CLI, acquires a token-verified remote deployment lock to prevent overlapping releases, creates a verified database backup and retained source snapshot, preserves production `.env`/backups, applies the complete `compose.yaml` + `compose.proxy.yaml` project (plus `compose.prebuilt.yaml` with `--prebuilt DIR`, which packages CI-built artifacts from `scripts/build-prebuilt.sh` instead of compiling on the server) with health waiting (preserving the external `caddy_default` route), verifies the internal listener and exact public documentation/API artifacts, and, if deployment fails, restores the source snapshot only when that is provably compatible (see [Rollback](#rollback)). Its host, path, public URL, and source-snapshot retention are configurable through the `SLIMLYTICS_DEPLOY_*`, `SLIMLYTICS_PUBLIC_URL`, and `SLIMLYTICS_RETAIN_RELEASES` environment variables documented by `scripts/deploy-production.sh --help`.

For an unmanaged installation:

1. Read release notes and migration notes.
2. Create and verify a backup.
3. Pull the desired tag.
4. Build without replacing running containers: `docker compose build`.
5. Apply with `docker compose up -d`.
6. Verify Compose health, `/health`, `/ready`, login, collection, reports, and SSE.
7. Keep the prior images and backup until verification is complete.

## Rollback

The managed deployment script rolls back a failed release only to a compatible, known-good release:

- **Known-good records.** After a release passes every post-deploy check, the script writes `.slimlytics-known-good/<revision>.json` beside the app directory (mode `0444`, created through a hard link so it is never overwritten; an existing record must be byte-identical). It records the source fingerprint and the running backend/frontend Docker image IDs (including prebuilt releases), tags them locally to survive replacement, verifies live migration history, and pins the revision to its exact SQLx migrations: each version with the SHA-384 checksum SQLx stores in `_sqlx_migrations.checksum`, plus the schema head. `scripts/release_compat.py record` produces it.
- **Verified snapshot.** Before syncing a release, the script snapshots the running source, fingerprints the snapshot (SHA-256 over every file) and checks the running revision's known-good record against the snapshot’s source, file modes and migrations. A missing revision, missing record or mismatched record makes the rollback target *unknown*.
- **Compatibility gate.** After a confirmed Compose apply, on failed smoke/verification or interrupt, the script reads the live `_sqlx_migrations` history (read-only) and requires it to equal the known-good record exactly: same versions, same checksums, all successful. SQLx refuses to start a binary when the database has a migration it does not know, so any migration applied by the failed release makes rollback incompatible.
- **Safe rollback.** When compatible, the snapshot is re-fingerprinted (a changed snapshot is refused), restored with the recorded application images (no pulls, builds or database restart), and post-rollback checks require the internal and public `/health` to report the known-good revision and `/ready` to pass. The script still exits non-zero because the release failed.
- **Refusal.** If apply completion is unconfirmed (migration activity may still be in progress), or when the target is unknown or the schema is incompatible or unreadable, nothing is restored: the failed release stays in place, an `ALERT:` line is printed, an optional JSON alert is posted to `SLIMLYTICS_DEPLOY_ALERT_WEBHOOK` (HTTPS; payload contains only the event, message and revisions), and the script exits `75`. Fix forward, or decide on a database restore deliberately.

Data, backups and migration history are never reverted automatically; database backups are never automatically restored because a database rollback is a separate destructive decision. The first deployment with this behavior has no known-good record for the release already running, so it cannot be rolled back automatically; it becomes known-good once it succeeds.

The remote host needs Python 3. The deploy account must own the known-good directory (restricted to `0700`) and its records; writable or symlinked records are not trusted. Keep the current `slimlytics-rollback-*` image tags; monitor disk usage and remove obsolete tags only after their snapshots expire. Missing images or failed post-checks alert and require manual intervention.

`make rollback-drill` exercises the real script against disposable local infrastructure — a temporary git origin, a local directory reached through an `ssh` shim, a Compose shim that emulates SQLx forward-only migrations, and a self-signed HTTPS stand-in for the public origin — covering a recorded first release, a failed smoke with safe rollback and post-rollback checks, a refused rollback after a migration, and a tampered known-good record. All fixture secrets are random per run.

For an unmanaged installation, application rollback is `git checkout <previous-tag>` followed by a rebuild. Database rollback requires restoring the pre-upgrade backup whenever a migration is not backward compatible. Never attempt to reverse a destructive migration by improvising SQL against production.

## Retention

Configure retention per site. The backend deletes expired raw events in bounded batches and should retain daily aggregates when configured. Monitor retention failures and PostgreSQL table growth.

## Scaling

The initial deployment uses one backend instance and PostgreSQL notifications for live events. Scale reporting and ingestion separately only after measuring saturation. Redis or NATS can replace the notification fan-out when multiple API instances or high event rates make PostgreSQL notifications insufficient.

## PostgreSQL maintenance

- Monitor database size, connections, replication/backup freshness, and long-running queries.
- Leave autovacuum enabled.
- Partition high-volume event tables before individual partitions become operationally painful.
- Use a least-privilege application role in production.

## Logging

Use structured logs. Do not log passwords, bearer tokens, write keys, complete database URLs, full IP addresses, or unredacted event payloads. Route logs to a system with retention and access controls appropriate to traffic metadata.

Compose limits each container log to three 10 MiB files and applies conservative CPU, memory, and PID limits. Monitor host disk space, PostgreSQL size, Compose health, and backup age; alert before disk usage reaches 80%.
