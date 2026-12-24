// Keep this list aligned with static/sitemap.xml. Only crawler-facing public pages get canonicals.
export const canonicalPaths = [
  '/',
  '/pricing',
  '/privacy',
  '/terms',
  '/about',
  '/demo',
  '/tools/tracker-check',
  '/tools/utm-builder',
  '/tools/privacy-analytics-comparison',
  '/tools/ai-crawler-checker',
  '/tools/ga4-migration',
  '/docs',
  '/docs/mcp',
  '/docs/cli',
  '/docs/api'
] as const;

const canonicalPathSet = new Set<string>(canonicalPaths);

export function canonicalUrl(origin: string, pathname: string): string | undefined {
  if (!canonicalPathSet.has(pathname)) return undefined;
  return new URL(pathname, origin).href;
}
