# First-party anti-adblock tracker delivery

Slimlytics can serve its tracker and collection beacon through the measured site's own domain using neutral, site-specific paths. This improves reliability without overriding consent, Do Not Track, or Global Privacy Control.

## Dashboard workflow

Open a site's **Settings → Anti-adblock tracking** panel:

1. Select Caddy, Nginx, or Apache.
2. Keep the generated JavaScript and beacon paths, or enter two unused neutral paths.
3. Save the configuration.
4. Copy the generated server configuration into the measured site's server block and reload the server.
5. Copy the minimal same-origin tracking code into the site's `<head>`.
6. Open both generated test links.

A site may receive defaults such as:

```text
JavaScript path: /456bbb63bb86.js
Beacon path:     /0d31360a3101
```

The matching installation code is deliberately minimal:

```html
<script async src="/456bbb63bb86.js"></script>
```

The generated server configuration keeps the write key out of the site's HTML snippet. Like any browser analytics ingestion key, it remains visible in the returned JavaScript bootstrap and grants collection access only—not dashboard or reporting access. The browser sends collection requests to the exact beacon path rather than to `/{beacon}/{writeKey}`.

## How it works

The generated configuration exposes exactly two same-origin routes:

- The JavaScript path proxies to a public Slimlytics bootstrap route containing the tracker and site initialization.
- The beacon path proxies to `/api/collect/{writeKey}`.

The bootstrap bundle initializes the tracker with `appendWriteKey: false`, preserving the exact browser-facing beacon path. It retains the standard tracker privacy behavior and sends each event in the collector's normal payload shape.

Server configurations are generated from validated structured fields. Users cannot change the Slimlytics upstream origin, and paths cannot contain nested segments, query strings, fragments, backslashes, or control characters.

## Proxy security

The generated Caddy, Nginx, and Apache configurations:

- Match only the two selected paths.
- Remove browser `Cookie` and `Authorization` headers before proxying.
- Remove upstream `Set-Cookie` responses.
- Preserve the request method, body, content type, origin, and user agent.
- Configure the upstream host and HTTPS SNI.
- Avoid trusting a browser-supplied `X-Forwarded-For` value.
- On the collection route only, send the visitor's IP as `X-Slimlytics-Client-IP` together with the site's `proxyKey` as `X-Slimlytics-Proxy-Key`.

## Visitor IPs through the proxy

The proxy connects to Slimlytics from the website's own server, so without help every visitor would appear to come from that server: locations would be unknown (or the server's datacenter), visitors with the same browser would merge into one, and rate limiting would be shared. The generated configurations therefore forward the visitor IP on the collection route (Caddy `{client_ip}`, Nginx `$remote_addr`, Apache `expr=%{REMOTE_ADDR}`), vouched for by the site's proxy key. Slimlytics uses that IP for location, visitor IDs, and rate limiting **only when the key matches the site**; otherwise it falls back to the connecting address, so the header cannot be used to spoof.

The proxy key is shown in the site's Anti-adblock tracking settings and returned as `proxyKey` on the site API. MCP tools return a configuration that reads it from the `SLIMLYTICS_PROXY_KEY` environment variable instead, plus the key's last four characters; only `setup_site` returns the full key, once, for a site it has just created (see [MCP.md](MCP.md#proxy-key)). **Treat it as a server-side secret.** It grants no account or ingestion access, but anyone holding it can send events that claim arbitrary visitor IPs, which fabricates visitors and locations and sidesteps per-IP rate limiting. Keep the generated configuration out of public repositories, or load the key from private deployment configuration (an environment variable or secrets store) rather than committing it. If it is exposed, rotate it with `POST /api/sites/{siteId}/rotate-proxy-key`; the old key stops being trusted immediately, so update and reload the proxy configuration with the new one.

Existing installations keep working but report the server's location until their proxy configuration is regenerated and reloaded.

If the measured site itself sits behind a CDN or load balancer, configure the web server to see real client addresses first (Caddy `trusted_proxies`, Nginx `real_ip`, Apache `mod_remoteip`); otherwise it forwards the CDN's address. Caddy replaces `X-Forwarded-For` by default unless global `trusted_proxies` behavior changes that policy.

## Server requirements

### Caddy

Place both generated `handle` blocks before a broad application fallback, then validate and reload:

```bash
caddy validate --config /etc/caddy/Caddyfile
caddy reload --config /etc/caddy/Caddyfile
```

### Nginx

Place both exact `location =` blocks inside the site's `server` block:

```bash
nginx -t
nginx -s reload
```

### Apache

The generated configuration uses anchored `ProxyPassMatch` directives and requires `proxy`, `proxy_http`, `ssl`, and `headers`. Validate and reload using the commands appropriate for the distribution, commonly:

```bash
apachectl configtest
apachectl graceful
```

## Verification

1. Open the generated JavaScript test link. It should return JavaScript with a `200` status and `X-Content-Type-Options: nosniff`.
2. Open the beacon test link. It should return `{"status":"ok"}` without inserting an analytics event.
3. Load a measured page and confirm the browser requests the custom JavaScript and beacon paths on the measured site's domain.
4. Confirm a new page view appears in Slimlytics.
5. Confirm denied consent and DNT suppress browser events. Confirm GPC sends a privacy-reduced event without title or custom properties.
6. Confirm unrelated paths still reach the measured application normally.

The legacy `/s.js` and `/api/e/{writeKey}` aliases remain available for backward compatibility, but new installations should use the generated per-site proxy flow.

## Optional Cloudflare edge

Slimlytics does not need to move its application or PostgreSQL database to Cloudflare. Cloudflare can sit in front of the existing Caddy deployment as a DNS and HTTP edge:

1. Move the domain's authoritative DNS to Cloudflare and proxy the Slimlytics record.
2. Use **Full (strict)** SSL/TLS mode so Cloudflare validates Caddy's certificate.
3. Enable the **Add visitor location headers** Managed Transform.
4. Keep `TRUST_PROXY=true` on the Slimlytics backend.
5. Purge the tracker paths from cache after tracker releases, or configure them for short cache lifetimes.
6. Verify a collection request and confirm country, region, and city populate in the dashboard.

The backend accepts Cloudflare location headers only when the request arrived through the configured trusted proxy chain. Do not expose the backend port publicly or trust browser-supplied forwarding/location headers.

Without Cloudflare, mount a MaxMind GeoLite2/GeoIP2 City database into the backend container and set `GEOIP_DATABASE_PATH` to its container path. Optionally mount an ASN database (DB-IP ASN Lite or GeoLite2-ASN) and set `GEOIP_ASN_DATABASE_PATH` to classify browser traffic from cloud and hosting networks as likely automated; `make geoip` downloads both DB-IP files. The database files are operational data and must not be committed.
