import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..', 'examples', 'sveltekit');
const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  return statSync(path).isDirectory() ? files(path) : [path];
});
const read = (path: string) => readFileSync(join(root, path), 'utf8');

describe('SvelteKit example', () => {
  it('records routes from afterNavigate in the root layout, only in the browser', () => {
    const layout = read('src/routes/+layout.svelte');
    expect(layout).toContain("from '$app/navigation'");
    expect(layout).toMatch(/afterNavigate\(\(navigation\) => recordNavigation\(analytics\(\), navigation\)\)/);
    const lib = read('src/lib/slimlytics.ts');
    expect(lib).toContain("from '@slimlytics/tracker/sveltekit'");
    expect(lib).toContain("from '$app/environment'");
    expect(lib).toContain('!browser');
  });

  it('reads only public env variables and no private modules', () => {
    for (const path of files(join(root, 'src'))) {
      const source = readFileSync(path, 'utf8');
      expect(source, path).not.toMatch(/\$env\/(static|dynamic)\/private|\$lib\/server/);
      const vars = [...source.matchAll(/env\.([A-Z0-9_]+)/g)].map((m) => m[1]);
      expect(vars.filter((name) => !name.startsWith('PUBLIC_')), path).toEqual([]);
      expect(source).not.toMatch(/slyt_|slrt_|TOKEN|SECRET/);
    }
  });

  it('ships an empty env template without credentials', () => {
    const env = read('.env.example');
    expect(env).toMatch(/^PUBLIC_SLIMLYTICS_WRITE_KEY=$/m);
    expect(env).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-/i);
    // Following the README creates a local .env; verify exclusion without accessing it.
    expect(read('.gitignore')).toMatch(/^\.env$/m);
  });

  it('does not forward cookies through server hooks', () => {
    expect(existsSync(join(root, 'src', 'hooks.server.ts'))).toBe(false);
  });

  it('exports the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./sveltekit'].import).toBe('./dist/sveltekit.js');
    expect(pkg.scripts.build).toContain('vite.sveltekit.config.ts');
  });
});
