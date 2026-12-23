// @vitest-environment node
import { createHash, randomUUID } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { createServer, type IncomingHttpHeaders, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ReactNativeAnalytics } from '../src/react-native';

const root = join(__dirname, '..', 'examples', 'react-native');
const read = (path: string) => readFileSync(join(root, path), 'utf8');
const APP_ORIGIN = 'https://app.example.com';

interface Example {
  analytics(): ReactNativeAnalytics;
  setConsent(granted: boolean): void;
  track(name: string, properties?: Record<string, string>): void;
  trackScreen(route: { name: string; key?: string } | undefined): void;
  reportInstallation(): Promise<string>;
}

describe('React Native example against a local collector', () => {
  let server: Server;
  let writeKey: string;
  let events: Array<{ headers: IncomingHttpHeaders; body: { name: string; url: string; screenWidth: number } }>;
  let requests: number;

  // Same contract as backend/src/app.rs: unknown key 404, origin not allowed 403, GET is a probe.
  beforeEach(async () => {
    writeKey = randomUUID();
    events = [];
    requests = 0;
    server = createServer((req, res) => {
      requests += 1;
      let raw = '';
      req.on('data', (chunk) => { raw += chunk; });
      req.on('end', () => {
        const reply = (status: number, body?: object) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(body && JSON.stringify(body)); };
        if (req.url !== `/api/collect/${writeKey}`) return reply(404);
        if (req.headers.origin !== APP_ORIGIN) return reply(403);
        if (req.method === 'GET') return reply(200, { status: 'ok', keyFingerprint: createHash('sha256').update(Buffer.from(writeKey.replaceAll('-', ''), 'hex')).digest('base64') });
        events.push({ headers: req.headers, body: JSON.parse(raw) });
        return reply(202);
      });
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    vi.stubGlobal('window', globalThis);
    vi.stubGlobal('__DEV__', true);
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_WRITE_KEY', writeKey);
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_ENDPOINT', `http://127.0.0.1:${(server.address() as AddressInfo).port}/api/collect`);
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_APP_ORIGIN', APP_ORIGIN);
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_REQUIRE_CONSENT', '');
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_DISABLED', '');
  });
  afterEach(async () => {
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  });

  const load = async (): Promise<Example> => {
    vi.resetModules();
    return await import(/* @vite-ignore */ join(root, 'analytics.ts')) as Example;
  };

  it('asks for consent, then delivers screens and events once', async () => {
    const app = await load();
    app.trackScreen({ name: 'Home', key: 'home' });
    await app.analytics().flush();
    expect(requests).toBe(0);

    app.setConsent(true);
    app.trackScreen({ name: 'Home', key: 'home' });
    app.trackScreen({ name: 'Pricing', key: 'pricing' });
    app.track('signup_click', { plan: 'pro' });
    // Imported here so it is the same module instance the freshly loaded example uses.
    (await import('./stubs/react-native')).AppState.emit('background');
    await vi.waitFor(() => expect(events).toHaveLength(3));
    expect(events.map(({ body }) => [body.name, body.url]).sort()).toEqual([
      ['pageview', `${APP_ORIGIN}/Home`],
      ['pageview', `${APP_ORIGIN}/Pricing`],
      ['signup_click', `${APP_ORIGIN}/Pricing`]
    ]);
    expect(events[0].headers['user-agent']).toBe('SlimlyticsReactNative/1.4.0 (Linux; Android 15)');
    expect(events[0].headers.cookie).toBeUndefined();
    expect(events[0].body.screenWidth).toBe(412);
    app.analytics().destroy();
  });

  it('reports a working installation, and one whose origin is not allowed', async () => {
    let app = await load();
    expect(await app.reportInstallation()).toMatch(/active.*accepts/);
    vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_APP_ORIGIN', 'https://other.example.com');
    app = await load();
    expect(await app.reportInstallation()).toContain('originRefused');
    expect(events).toHaveLength(0);
  });

  it('sends nothing for any nonempty disabled value except false', async () => {
    for (const value of ['true', '1', 'TRUE']) {
      vi.stubEnv('EXPO_PUBLIC_SLIMLYTICS_DISABLED', value);
      const app = await load();
      app.setConsent(true);
      app.trackScreen({ name: 'Home' });
      await app.analytics().flush();
      expect(app.analytics().diagnostics().status).toBe('disabled');
    }
    expect(requests).toBe(0);
  });
});

describe('React Native example files', () => {
  it('tracks from the NavigationContainer callbacks', () => {
    const app = read('App.tsx');
    expect(app).toMatch(/onReady=\{onScreen\}/);
    expect(app).toMatch(/onStateChange=\{onScreen\}/);
    expect(app).toContain('getCurrentRoute()');
  });

  it('reads only public build settings and ships an empty env template', () => {
    for (const name of readdirSync(root).filter((file) => /\.tsx?$/.test(file))) {
      const source = read(name);
      expect(source, name).not.toMatch(/slyt_|slrt_|TOKEN|SECRET/);
      for (const [, variable] of source.matchAll(/process\.env\.(\w+)/g)) expect(variable).toMatch(/^EXPO_PUBLIC_SLIMLYTICS_/);
    }
    expect(read('.env.example')).toMatch(/^EXPO_PUBLIC_SLIMLYTICS_WRITE_KEY=$/m);
    expect(read('.gitignore')).toMatch(/^\.env$/m);
  });

  it('exports and builds the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./react-native']).toMatchObject({ import: './dist/react-native.js', default: './dist/react-native.js' });
    expect(pkg.scripts.build).toContain('vite.react-native.config.ts');
    expect(JSON.stringify(pkg.dependencies ?? {})).not.toContain('react-native');
  });
});
