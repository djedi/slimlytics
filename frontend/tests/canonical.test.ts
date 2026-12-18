import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { canonicalUrl, canonicalPaths } from '#lib/canonical.ts';

const sitemap = readFileSync(resolve(__dirname, '../static/sitemap.xml'), 'utf8');
const sitemapPaths = [...sitemap.matchAll(/<loc>https:\/\/slimlytics\.com([^<]+)<\/loc>/g)].map(
  (match) => match[1]
);

describe('public canonicals', () => {
  it('covers every sitemap page and no disallowed route', () => {
    expect(canonicalPaths).toEqual(sitemapPaths);
  });

  it('uses the request origin and omits query parameters', () => {
    expect(canonicalUrl('https://slimlytics.com', '/docs/mcp')).toBe('https://slimlytics.com/docs/mcp');
    expect(canonicalUrl('https://staging.example.test', '/')).toBe('https://staging.example.test/');
  });

  it('does not canonicalize auth, app, API, or tracker routes', () => {
    for (const path of ['/login', '/register', '/app', '/api/health', '/p/key/beacon']) {
      expect(canonicalUrl('https://slimlytics.com', path)).toBeUndefined();
    }
  });
});
