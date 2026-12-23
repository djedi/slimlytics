import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..', 'examples', 'astro');
const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  return statSync(path).isDirectory() ? files(path) : [path];
});
const read = (path: string) => readFileSync(join(root, path), 'utf8');

describe('Astro example', () => {
  it('registers the integration in astro.config.mjs with view transitions in the layout', () => {
    const config = read('astro.config.mjs');
    expect(config).toContain("import { slimlytics } from '@slimlytics/tracker/astro'");
    expect(config).toMatch(/integrations:\s*\[\s*slimlytics\(/);
    expect(read('src/layouts/Layout.astro')).toContain('<ClientRouter />');
  });

  it('persists the dismissed banner across router swaps and omits it when disabled', () => {
    expect(read('src/components/ConsentBanner.astro')).toContain('.hidden = true');
    expect(read('src/layouts/Layout.astro')).toContain("PUBLIC_SLIMLYTICS_DISABLED !== 'true'");
  });

  it('reads only public env variables and no server secrets', () => {
    const sources = [join(root, 'astro.config.mjs'), ...files(join(root, 'src'))];
    for (const path of sources) {
      const source = readFileSync(path, 'utf8');
      const vars = [...source.matchAll(/env\.([A-Z0-9_]+)/g)].map((m) => m[1]);
      expect(vars.filter((name) => !name.startsWith('PUBLIC_')), path).toEqual([]);
      expect(source, path).not.toMatch(/slyt_|slrt_|TOKEN|SECRET|astro:env\/server/);
    }
  });

  it('ships an empty env template without credentials and ignores local .env', () => {
    const env = read('.env.example');
    expect(env).toMatch(/^PUBLIC_SLIMLYTICS_WRITE_KEY=$/m);
    expect(env).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-/i);
    expect(read('.gitignore')).toMatch(/^\.env$/m);
  });

  it('has no middleware or endpoint that could forward cookies', () => {
    expect(existsSync(join(root, 'src', 'middleware.ts'))).toBe(false);
    expect(files(join(root, 'src', 'pages')).every((p) => p.endsWith('.astro'))).toBe(true);
  });

  it('exports the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./astro'].import).toBe('./dist/astro.js');
    expect(pkg.scripts.build).toContain('vite.astro.config.ts');
  });
});
