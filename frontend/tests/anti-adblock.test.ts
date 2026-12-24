import { describe, expect, it } from 'vitest';
import {
  antiAdblockSnippet,
  proxyConfig,
  proxyTestLinks,
  trackerBootstrapSource,
  validAntiAdblockPath,
  type AntiAdblockConfig
} from '../src/lib/anti-adblock';

const config: AntiAdblockConfig = {
  serverType: 'caddy',
  jsPath: '/456bbb63bb86.js',
  beaconPath: '/0d31360a3101'
};

const site = {
  domain: 'example.com',
  writeKey: 'd8f6f152-7a9e-4eb9-a8a1-468db4c0ea33'
};

it('uses the same minimum path length as the backend validator', () => {
  expect(validAntiAdblockPath('/abcde.js', 'js')).toBe(false);
  expect(validAntiAdblockPath('/abcdef.js', 'js')).toBe(true);
});

it('generates the same minimal same-origin script shape as Clicky', () => {
  expect(antiAdblockSnippet(config.jsPath)).toBe(
    '<script async src="/456bbb63bb86.js"></script>'
  );
});

describe('automatic event opt-ins', () => {
  it('adds only changes from the defaults to the snippet, in a stable order', () => {
    expect(antiAdblockSnippet(config.jsPath, {})).toBe('<script async src="/456bbb63bb86.js"></script>');
    expect(antiAdblockSnippet(config.jsPath, { outbound: false, downloads: false })).toBe(
      '<script async src="/456bbb63bb86.js"></script>'
    );
    expect(antiAdblockSnippet(config.jsPath, { video: true, scroll: true, downloads: false, errors: true })).toBe(
      '<script async src="/456bbb63bb86.js" data-auto-events="scroll,errors,video"></script>'
    );
  });

  it('ignores unknown keys so nothing can be injected into the attribute', () => {
    const hostile = { 'x"><script>': true } as unknown as Parameters<typeof antiAdblockSnippet>[1];
    expect(antiAdblockSnippet(config.jsPath, hostile)).toBe('<script async src="/456bbb63bb86.js"></script>');
  });

  it('lets the bootstrap read opt-ins from the installed script tag', () => {
    const source = trackerBootstrapSource('/* tracker */', site.writeKey, config.beaconPath);
    expect(source).toContain('autoEventOptionsFromScript(document.currentScript)');
    expect(source).toContain('webVitalsOptionsFromScript(document.currentScript)');
    expect(source).toContain('heatmapOptionsFromScript(document.currentScript)');
    expect(source).toContain('dataset.consent');
  });
});

describe('proxyConfig', () => {
  it('generates a Caddy configuration for both exact paths', () => {
    const output = proxyConfig(config, site, 'https://slimlytics.com');
    expect(output).toContain('handle /456bbb63bb86.js {');
    expect(output).toContain('rewrite /456bbb63bb86.js /p/d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33/0d31360a3101');
    expect(output).toContain('handle /0d31360a3101 {');
    expect(output).toContain('rewrite /0d31360a3101 /api/collect/d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33');
    expect(output.match(/reverse_proxy https:\/\/slimlytics\.com/g)).toHaveLength(2);
  });

  it('generates an Nginx configuration with TLS SNI and both paths', () => {
    const output = proxyConfig({ ...config, serverType: 'nginx' }, site, 'https://slimlytics.com');
    expect(output).toContain('location = /456bbb63bb86.js {');
    expect(output).toContain('proxy_ssl_server_name on;');
    expect(output).toContain('proxy_pass https://slimlytics.com/p/d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33/0d31360a3101;');
    expect(output).toContain('location = /0d31360a3101 {');
  });

  it('generates an Apache configuration with anchored proxy targets', () => {
    const output = proxyConfig({ ...config, serverType: 'apache' }, site, 'https://slimlytics.com');
    expect(output).toContain('SSLProxyEngine On');
    expect(output).toContain('ProxyPassMatch "^/456bbb63bb86\\.js$" "https://slimlytics.com/p/d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33/0d31360a3101"');
    expect(output).toContain('ProxyPassMatch "^/0d31360a3101$" "https://slimlytics.com/api/collect/d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33"');
  });

  it.each(['caddy', 'nginx', 'apache'] as const)('strips credentials and upstream cookies in %s config', (serverType) => {
    const output = proxyConfig({ ...config, serverType }, site, 'https://slimlytics.com');
    expect(output).toMatch(/Cookie/);
    expect(output).toMatch(/Authorization/);
    expect(output).toMatch(/Set-Cookie/);
  });

  it('sets HTTPS SNI and a non-spoofable client address in Nginx config', () => {
    const output = proxyConfig({ ...config, serverType: 'nginx' }, site, 'https://slimlytics.com');
    expect(output).toContain('proxy_ssl_name slimlytics.com;');
    expect(output).toContain('proxy_set_header X-Forwarded-For $remote_addr;');
  });

  it('removes a browser-supplied client address before Apache adds its proxy address', () => {
    const output = proxyConfig({ ...config, serverType: 'apache' }, site, 'https://slimlytics.com');
    expect(output).toContain('RequestHeader unset X-Forwarded-For');
  });
});

it('creates same-origin links that test the configured JavaScript and beacon paths', () => {
  expect(proxyTestLinks(site.domain, config)).toEqual({
    script: 'https://example.com/456bbb63bb86.js',
    beacon: 'https://example.com/0d31360a3101'
  });
});

it('creates a bootstrap payload that initializes the bundled tracker with the exact beacon path', () => {
  const source = trackerBootstrapSource('/* tracker */', site.writeKey, config.beaconPath);
  expect(source).toContain('/* tracker */');
  expect(source).toContain('window.Slimlytics.init(');
  expect(source).toContain('"writeKey":"d8f6f152-7a9e-4eb9-a8a1-468db4c0ea33"');
  expect(source).toContain('"endpoint":"/0d31360a3101"');
  expect(source).toContain('"appendWriteKey":false');
});

it('rejects unsafe bootstrap parameters instead of emitting executable input', () => {
  expect(() => trackerBootstrapSource('', 'not-a-uuid', '/0d31360a3101')).toThrow();
  expect(() => trackerBootstrapSource('', site.writeKey, '/bad\";alert(1)//')).toThrow();
});

it('forwards the visitor IP with the proxy key on the beacon route only', () => {
  const proxyKey = '6f1f6c2e-1d5e-4a3b-9f0e-2b7d6c5a4f31';
  const keyed = { ...site, proxyKey };
  const expected = {
    caddy: 'header_up X-Slimlytics-Client-IP {client_ip}',
    nginx: 'proxy_set_header X-Slimlytics-Client-IP $remote_addr;',
    apache: 'RequestHeader set X-Slimlytics-Client-IP "expr=%{REMOTE_ADDR}"'
  } as const;
  for (const serverType of ['caddy', 'nginx', 'apache'] as const) {
    const output = proxyConfig({ ...config, serverType }, keyed, 'https://slimlytics.com');
    expect(output).toContain(expected[serverType]);
    expect(output.split(proxyKey)).toHaveLength(2);
    expect(output.indexOf(proxyKey)).toBeGreaterThan(output.indexOf('# BEACON'));
  }
  // Older API responses without a proxy key keep generating valid configs without the headers.
  expect(proxyConfig(config, site, 'https://slimlytics.com')).not.toContain('X-Slimlytics-Client-IP');
  expect(() => proxyConfig(config, { ...site, proxyKey: 'nope"; evil' }, 'https://slimlytics.com')).toThrow();
});

it('references SLIMLYTICS_PROXY_KEY when only the key hint is available', () => {
  const hinted = { ...site, proxyKeyHint: '…4f31' };
  const expected = {
    caddy: 'header_up X-Slimlytics-Proxy-Key {$SLIMLYTICS_PROXY_KEY}',
    nginx: 'proxy_set_header X-Slimlytics-Proxy-Key ${SLIMLYTICS_PROXY_KEY};',
    apache: 'RequestHeader set X-Slimlytics-Proxy-Key "${SLIMLYTICS_PROXY_KEY}"'
  } as const;
  for (const serverType of ['caddy', 'nginx', 'apache'] as const) {
    const output = proxyConfig({ ...config, serverType }, hinted, 'https://slimlytics.com');
    expect(output).toContain(expected[serverType]);
    expect(output.indexOf('SLIMLYTICS_PROXY_KEY')).toBeGreaterThan(output.indexOf('# BEACON'));
  }
});
