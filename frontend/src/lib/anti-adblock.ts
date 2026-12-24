export type AntiAdblockServer = 'caddy' | 'nginx' | 'apache';

export interface AntiAdblockConfig {
  serverType: AntiAdblockServer;
  jsPath: string;
  beaconPath: string;
}

interface ProxySite {
  domain: string;
  writeKey: string;
  /** Vouches for the visitor IP the beacon route forwards; only returned to site owners and admins. */
  proxyKey?: string;
  /** Last four characters of the proxy key; present when the key itself is withheld. */
  proxyKeyHint?: string;
}

/** Environment variable the configuration reads the proxy key from when the key is withheld. */
export const PROXY_KEY_ENV = 'SLIMLYTICS_PROXY_KEY';

/** `SLIMLYTICS_PROXY_KEY` in each server's environment-variable syntax. */
export function proxyKeyPlaceholder(server: AntiAdblockServer): string {
  return server === 'caddy' ? `{$${PROXY_KEY_ENV}}` : `\${${PROXY_KEY_ENV}}`;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const JS_PATH = /^\/[A-Za-z0-9][A-Za-z0-9._~-]{5,62}\.js$/;
const BEACON_PATH = /^\/[A-Za-z0-9][A-Za-z0-9._~-]{5,63}$/;

export function validAntiAdblockPath(path: string, kind: 'js' | 'beacon'): boolean {
  return (kind === 'js' ? JS_PATH : BEACON_PATH).test(path);
}

function assertConfig(config: AntiAdblockConfig, writeKey?: string): void {
  if (!validAntiAdblockPath(config.jsPath, 'js')) throw new Error('Invalid JavaScript path');
  if (!validAntiAdblockPath(config.beaconPath, 'beacon')) throw new Error('Invalid beacon path');
  if (config.jsPath === config.beaconPath) throw new Error('Proxy paths must be different');
  if (writeKey && !UUID.test(writeKey)) throw new Error('Invalid write key');
}

function upstream(value: string): { origin: string; host: string; hostname: string } {
  const url = new URL(value);
  if (url.protocol !== 'https:' && url.protocol !== 'http:') throw new Error('Invalid analytics origin');
  if (url.pathname !== '/' || url.search || url.hash) throw new Error('Analytics origin cannot contain a path');
  return { origin: url.origin, host: url.host, hostname: url.hostname };
}

function regexEscape(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** Automatic tracker events, mirroring the tracker's `AutoEventKey`. */
export type AutoEventKey = 'outbound' | 'downloads' | 'forms' | 'scroll' | 'cta' | 'errors' | 'notFound' | 'video';
export type AutoEvents = Partial<Record<AutoEventKey, boolean>>;

export const AUTO_EVENT_OPTIONS: ReadonlyArray<{ key: AutoEventKey; label: string; hint: string; defaultOn: boolean }> = [
  { key: 'outbound', label: 'Outbound links', hint: 'Clicks to other sites (origin and path only).', defaultOn: false },
  { key: 'downloads', label: 'File downloads', hint: 'Clicks on PDF, ZIP, CSV and similar files.', defaultOn: false },
  { key: 'forms', label: 'Form submissions', hint: 'Form ID or name, method and sanitized destination. Never field values.', defaultOn: false },
  { key: 'scroll', label: 'Scroll depth', hint: '25, 50, 75 and 100% once per page.', defaultOn: false },
  { key: 'cta', label: 'CTA clicks', hint: 'Elements marked data-slimlytics-cta="name".', defaultOn: false },
  { key: 'errors', label: 'JavaScript errors', hint: 'Error classes and locations, at most 5 per page.', defaultOn: false },
  { key: 'notFound', label: '404 pages', hint: 'Pages with <meta name="slimlytics-status" content="404">; feeds 404 spike alerts.', defaultOn: false },
  { key: 'video', label: 'Video engagement', hint: 'Play, 25/50/75% progress and completion.', defaultOn: false }
];

/** The `data-auto-events` value for `selected`, listing only differences from the defaults. */
export function autoEventsAttribute(selected: AutoEvents = {}): string {
  const enabled: string[] = [];
  const disabled: string[] = [];
  for (const option of AUTO_EVENT_OPTIONS) {
    const value = selected[option.key];
    if (value === undefined || value === option.defaultOn) continue;
    (value ? enabled : disabled).push(value ? option.key : `-${option.key}`);
  }
  return [...enabled, ...disabled].join(',');
}

export function antiAdblockSnippet(jsPath: string, autoEvents?: AutoEvents): string {
  if (!validAntiAdblockPath(jsPath, 'js')) throw new Error('Invalid JavaScript path');
  const attribute = autoEventsAttribute(autoEvents);
  return attribute
    ? `<script async src="${jsPath}" data-auto-events="${attribute}"></script>`
    : `<script async src="${jsPath}"></script>`;
}

export function proxyConfig(config: AntiAdblockConfig, site: ProxySite, analyticsOrigin: string): string {
  assertConfig(config, site.writeKey);
  const analytics = upstream(analyticsOrigin);
  const bootstrap = `/p/${site.writeKey}/${config.beaconPath.slice(1)}`;
  const collect = `/api/collect/${site.writeKey}`;

  // The beacon route forwards the visitor's IP, vouched for by the site's proxy key, so
  // locations and visitor IDs reflect the visitor rather than this web server.
  if (site.proxyKey !== undefined && !UUID.test(site.proxyKey)) throw new Error('Invalid proxy key');
  // Without the key (viewers), reference it from the server's environment instead.
  const key = site.proxyKey ?? (site.proxyKeyHint ? proxyKeyPlaceholder(config.serverType) : undefined);
  const caddyClientIp = key
    ? `\n\t\theader_up X-Slimlytics-Client-IP {client_ip}\n\t\theader_up X-Slimlytics-Proxy-Key ${key}`
    : '';
  const nginxClientIp = key
    ? `\n    proxy_set_header X-Slimlytics-Client-IP $remote_addr;\n    proxy_set_header X-Slimlytics-Proxy-Key ${key};`
    : '';
  const apacheClientIp = key
    ? `\n<LocationMatch "^${regexEscape(config.beaconPath)}$">\n    RequestHeader set X-Slimlytics-Client-IP "expr=%{REMOTE_ADDR}"\n    RequestHeader set X-Slimlytics-Proxy-Key "${key}"\n</LocationMatch>`
    : '';

  if (config.serverType === 'caddy') {
    return `### SLIMLYTICS ANTI-ADBLOCK PROXY - https://github.com/djedi/slimlytics/blob/main/docs/FIRST_PARTY_PROXY.md
### COPY INTO YOUR WEBSITE'S CADDYFILE

# TRACKING CODE
handle ${config.jsPath} {
\trewrite ${config.jsPath} ${bootstrap}
\treverse_proxy ${analytics.origin} {
\t\theader_up Host {upstream_hostport}
\t\theader_up -Cookie
\t\theader_up -Authorization
\t\theader_down -Set-Cookie
\t}
}

# BEACON
handle ${config.beaconPath} {
\trewrite ${config.beaconPath} ${collect}
\treverse_proxy ${analytics.origin} {
\t\theader_up Host {upstream_hostport}
\t\theader_up -Cookie
\t\theader_up -Authorization${caddyClientIp}
\t\theader_down -Set-Cookie
\t}
}

### /SLIMLYTICS`;
  }

  if (config.serverType === 'nginx') {
    return `# SLIMLYTICS ANTI-ADBLOCK PROXY - https://github.com/djedi/slimlytics/blob/main/docs/FIRST_PARTY_PROXY.md
# Add these locations inside your website's server block.

# TRACKING CODE
location = ${config.jsPath} {
    proxy_set_header Host ${analytics.host};
    proxy_set_header Cookie "";
    proxy_set_header Authorization "";
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_hide_header Set-Cookie;
    proxy_ssl_server_name on;
    proxy_ssl_name ${analytics.hostname};
    proxy_pass ${analytics.origin}${bootstrap};
}

# BEACON
location = ${config.beaconPath} {
    proxy_set_header Host ${analytics.host};
    proxy_set_header Cookie "";
    proxy_set_header Authorization "";
    proxy_set_header X-Forwarded-For $remote_addr;${nginxClientIp}
    proxy_hide_header Set-Cookie;
    proxy_ssl_server_name on;
    proxy_ssl_name ${analytics.hostname};
    proxy_pass ${analytics.origin}${collect};
}`;
  }

  return `# SLIMLYTICS ANTI-ADBLOCK PROXY - https://github.com/djedi/slimlytics/blob/main/docs/FIRST_PARTY_PROXY.md
# Requires mod_proxy, mod_proxy_http, mod_ssl, and mod_headers.

SSLProxyEngine On

# TRACKING CODE
ProxyPassMatch "^${regexEscape(config.jsPath)}$" "${analytics.origin}${bootstrap}"

# BEACON
ProxyPassMatch "^${regexEscape(config.beaconPath)}$" "${analytics.origin}${collect}"

<LocationMatch "^(?:${regexEscape(config.jsPath)}|${regexEscape(config.beaconPath)})$">
    RequestHeader unset Cookie
    RequestHeader unset Authorization
    RequestHeader unset X-Forwarded-For
    Header always unset Set-Cookie
</LocationMatch>${apacheClientIp}`;
}

export function proxyTestLinks(domain: string, config: AntiAdblockConfig): { script: string; beacon: string } {
  assertConfig(config);
  const origin = /^https?:\/\//i.test(domain) ? new URL(domain).origin : `https://${domain}`;
  return { script: `${origin}${config.jsPath}`, beacon: `${origin}${config.beaconPath}` };
}

export function trackerBootstrapSource(trackerSource: string, writeKey: string, beaconPath: string): string {
  const config: AntiAdblockConfig = { serverType: 'caddy', jsPath: '/proxyx.js', beaconPath };
  assertConfig(config, writeKey);
  const options = JSON.stringify({ writeKey, endpoint: beaconPath, appendWriteKey: false });
  // `data-auto-events` / `data-scroll-thresholds` on the installed script tag choose automatic events.
  return `${trackerSource}\n;window.Slimlytics.init(Object.assign(${options}, { consent: document.currentScript?.dataset.consent === "denied" ? "denied" : "granted", gpcMode: document.currentScript?.dataset.gpcMode === "deny" ? "deny" : "reduce", autoTrack: document.currentScript?.dataset.autoTrack !== "false" }, window.Slimlytics.autoEventOptionsFromScript ? window.Slimlytics.autoEventOptionsFromScript(document.currentScript) : {}, window.Slimlytics.webVitalsOptionsFromScript ? window.Slimlytics.webVitalsOptionsFromScript(document.currentScript) : {}, window.Slimlytics.heatmapOptionsFromScript ? window.Slimlytics.heatmapOptionsFromScript(document.currentScript) : {}));\n`;
}
