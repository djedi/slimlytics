import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..', 'examples', 'nextjs');
const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  return statSync(path).isDirectory() ? files(path) : [path];
});
const read = (path: string) => readFileSync(join(root, path), 'utf8');

describe('Next.js example', () => {
  it('tracks routes from a client component wrapped in Suspense', () => {
    const source = read('app/slimlytics.tsx');
    expect(source.startsWith("'use client';")).toBe(true);
    expect(source).toContain('usePathname()');
    expect(source).toContain('useSearchParams()');
    expect(source).toContain('<Suspense');
    expect(source).toContain("from '@slimlytics/tracker/nextjs'");
    expect(read('app/layout.tsx')).toContain('<SlimlyticsAnalytics />');
  });

  it('waits for both navigation hooks in hybrid apps without skipping empty queries', () => {
    const source = read('app/slimlytics.tsx');
    expect(source).toContain('useSearchParams()?.toString()');
    expect(source).toMatch(/useEffect\(\(\) => \{\s*if \(pathname == null \|\| search == null\) return;\s*const instance = analytics\(\);/);
  });

  it('exposes only NEXT_PUBLIC_ variables to client code', () => {
    for (const path of files(join(root, 'app'))) {
      const source = readFileSync(path, 'utf8');
      const vars = [...source.matchAll(/process\.env\.([A-Z0-9_]+)/g)].map((m) => m[1]);
      expect(vars.filter((name) => name !== 'NODE_ENV' && !name.startsWith('NEXT_PUBLIC_')), path).toEqual([]);
      expect(source).not.toMatch(/slyt_|slrt_|TOKEN|SECRET/);
    }
  });

  it('does not proxy application cookies via Next rewrites', () => {
    for (const file of readdirSync(root).filter(name => name.startsWith('next.config.'))) {
      expect(read(file)).not.toContain('rewrites');
    }
  });

  it('allows exact beacon endpoints without changing the collector default', () => {
    expect(read('.env.example')).toContain('NEXT_PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY=true');
    expect(read('app/slimlytics.tsx')).toContain("appendWriteKey: process.env.NEXT_PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY !== 'false'");
  });

  it('ships an empty env template without credentials', () => {
    const env = read('.env.example');
    expect(env).toMatch(/^NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY=$/m);
    expect(env).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-/i);
  });

  it('exports the integration as a package subpath', () => {
    const pkg = JSON.parse(readFileSync(join(__dirname, '..', 'package.json'), 'utf8'));
    expect(pkg.exports['./nextjs'].import).toBe('./dist/nextjs.js');
    expect(pkg.scripts.build).toContain('vite.nextjs.config.ts');
  });
});
