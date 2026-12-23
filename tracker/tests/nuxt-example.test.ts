import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..', 'examples', 'nuxt');
const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  return statSync(path).isDirectory() ? files(path) : [path];
});
const read = (path: string) => readFileSync(join(root, path), 'utf8');
const sources = () => [
  join(root, 'nuxt.config.ts'),
  join(root, 'app.vue'),
  ...['pages', 'plugins', 'components'].flatMap((dir) => files(join(root, dir)))
];

describe('Nuxt example', () => {
  it('installs tracking from a client-only plugin using the router', () => {
    const plugin = read('plugins/slimlytics.client.ts');
    expect(plugin).toContain("from '@slimlytics/tracker/nuxt'");
    expect(plugin).toContain('defineNuxtPlugin');
    expect(plugin).toContain('installNuxtTracking(nuxtApp.$router');
    expect(plugin).toContain('useRuntimeConfig().public.slimlytics');
  });

  it('declares only public runtime config', () => {
    const config = read('nuxt.config.ts');
    expect(config).toMatch(/runtimeConfig:\s*\{\s*(\/\/[^\n]*\n\s*)*public:\s*\{\s*slimlytics:/);
  });

  it('contains no server code or secrets', () => {
    expect(existsSync(join(root, 'server'))).toBe(false);
    expect(existsSync(join(root, 'middleware'))).toBe(false);
    for (const path of sources()) {
      expect(readFileSync(path, 'utf8'), path).not.toMatch(/slyt_|slrt_|TOKEN|SECRET|process\.env/);
    }
  });

  it('ships an empty env template and ignores local .env', () => {
    const env = read('.env.example');
    expect(env).toMatch(/^NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY=$/m);
    expect(env).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-/i);
    expect(read('.gitignore')).toMatch(/^\.env$/m);
  });

  it('exports the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./nuxt'].import).toBe('./dist/nuxt.js');
    expect(pkg.scripts.build).toContain('vite.nuxt.config.ts');
  });
});
