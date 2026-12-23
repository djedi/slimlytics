import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Transport } from '../src/index';
import { readLaravelConfig, resetLaravelAnalytics, resolveLaravelOptions, startLaravelTracking } from '../src/laravel';

const root = join(__dirname, '..', 'examples', 'laravel');
const read = (path: string) => readFileSync(join(root, path), 'utf8');
const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  return statSync(path).isDirectory() ? files(path) : [path];
});
// Blade's {{ }} uses htmlspecialchars(ENT_QUOTES).
const escapeHtml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
  .replace(/"/g, '&quot;').replace(/'/g, '&#039;');

/** Minimal Blade emulation for the partial (PHP is not required to run the suite). */
function renderPartial(config: Record<string, unknown>): string {
  const value = (k: string) => config[k];
  return read('resources/views/partials/slimlytics.blade.php')
    .replace(/\{\{--[\s\S]*?--\}\}/g, '')
    .replace(/\{\{\s*config\('([\w.]+)'\)\s*\?\s*'true'\s*:\s*'false'\s*\}\}/g, (_m, k) => (value(k) ? 'true' : 'false'))
    .replace(/\{\{\s*config\('([\w.]+)'\)\s*\}\}/g, (_m, k) => escapeHtml(String(value(k) ?? '')));
}

describe('Laravel example', () => {
  afterEach(() => { resetLaravelAnalytics(); document.head.innerHTML = ''; vi.restoreAllMocks(); });

  it('reads public settings from config/services.php env entries, never an API token', () => {
    const services = read('config/services.php');
    for (const env of ['SLIMLYTICS_WRITE_KEY', 'SLIMLYTICS_ENDPOINT', 'SLIMLYTICS_REQUIRE_CONSENT', 'SLIMLYTICS_DISABLED']) {
      expect(services).toContain(`env('${env}'`);
    }
    expect(services).not.toMatch(/TOKEN|SECRET/);
    expect(services).toContain("? $key : ''");
    expect(services).toContain("? $endpoint : ''");
  });

  it('renders meta tags from the Blade partial that start tracking', async () => {
    const key = randomUUID();
    document.head.innerHTML = renderPartial({
      'services.slimlytics.write_key': key,
      'services.slimlytics.endpoint': '/api/collect',
      'services.slimlytics.require_consent': false,
      'services.slimlytics.disabled': false
    });
    expect(document.head.innerHTML).not.toContain('{{');
    const send = vi.fn<Transport>().mockResolvedValue(true);
    const analytics = startLaravelTracking({ ...resolveLaravelOptions(readLaravelConfig(document)), transport: send });
    await analytics.flush();
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0][0]).toContain(key);
  });

  it('honours SLIMLYTICS_DISABLED and SLIMLYTICS_REQUIRE_CONSENT from the partial', () => {
    document.head.innerHTML = renderPartial({ 'services.slimlytics.disabled': true, 'services.slimlytics.require_consent': true });
    expect(resolveLaravelOptions(readLaravelConfig(document))).toMatchObject({ disabled: true, consent: 'denied' });
  });

  it('escapes hostile config values instead of injecting markup', () => {
    document.head.innerHTML = renderPartial({ 'services.slimlytics.endpoint': '"><script>x</script>' });
    expect(document.head.querySelector('script')).toBeNull();
    expect(() => resolveLaravelOptions(readLaravelConfig(document))).toThrow(/endpoint/);
  });

  it('wires the Vite entry to Blade events and consent', () => {
    const app = read('resources/js/app.js');
    expect(app).toContain("from '@slimlytics/tracker/laravel'");
    expect(app).toContain('startLaravelTracking(resolveLaravelOptions(readLaravelConfig(document)))');
    expect(read('resources/views/layouts/app.blade.php')).toMatch(/@include\('partials\.slimlytics'\)[\s\S]*@vite\(/);
    expect(read('resources/views/pricing.blade.php')).toContain('data-slimlytics-event');
    expect(read('resources/views/layouts/app.blade.php')).toContain('data-slimlytics-consent');
  });

  it('contains no secrets and ships an empty env template', () => {
    for (const path of [...files(join(root, 'resources')), join(root, 'routes', 'web.php')]) {
      expect(readFileSync(path, 'utf8'), path).not.toMatch(/slyt_|slrt_|TOKEN|SECRET|import\.meta\.env/);
    }
    const env = read('.env.example');
    expect(env).toMatch(/^SLIMLYTICS_WRITE_KEY=$/m);
    expect(env).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-/i);
    expect(read('.gitignore')).toMatch(/^\.env$/m);
  });

  it('exports the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./laravel'].import).toBe('./dist/laravel.js');
    expect(pkg.scripts.build).toContain('vite.laravel.config.ts');
  });
});
