# Slimlytics WordPress example

A disposable local WordPress with the Slimlytics plugin and a small companion plugin that adds one optional
custom event and a consent panel. Needs Docker with Compose, and `openssl`.

```sh
cd tracker && npm ci && npm run build     # builds the plugin's script
cd examples/wordpress
export SLIMLYTICS_WRITE_KEY='replace-with-public-site-uuid'
export SLIMLYTICS_ENDPOINT=http://localhost:8080/api/collect
bash start.sh
```

The database password is generated into `.env` (ignored by Git) and the admin password is generated and
printed on the first run. WordPress listens on `127.0.0.1` only; set `WORDPRESS_PORT` before the first run to
change the port from 8088.

Allow `http://localhost:8088` in site settings. Open it, then `/pricing/`: the Network panel shows one
`/api/collect/…` page view per page. **Start trial** sends `signup_click` within five seconds. Run
`slimlytics.status()` in the console, and see **Tools → Site Health** in the dashboard. Run
`SLIMLYTICS_REQUIRE_CONSENT=true bash start.sh` to try the consent panel, or
`SLIMLYTICS_DISABLED=true bash start.sh` to turn collection off.

Test with `bash ../../wordpress/tests/run.sh`. Remove everything with `docker compose down -v && rm .env`. See
[docs/WORDPRESS.md](../../../docs/WORDPRESS.md) for the full guide.
