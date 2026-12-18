import { createHash } from 'node:crypto';
import type { RequestHandler } from './$types';
import trackerBundle from '#lib/server/generated/tracker.iife.txt?raw';
import { trackerBootstrapSource } from '#lib/anti-adblock.ts';

const MAX_CACHE_ENTRIES = 512;
const CACHE_CONTROL = 'public, max-age=300, stale-while-revalidate=86400';
const compiledCache = new Map<string, { source: string; etag: string }>();

function getCompiled(writeKey: string, beacon: string): { source: string; etag: string } {
  const key = `${writeKey}:${beacon}`;
  const cached = compiledCache.get(key);
  if (cached) return cached;
  const source = trackerBootstrapSource(trackerBundle, writeKey, `/${beacon}`);
  const etag = `"${createHash('sha256').update(source).digest('hex')}"`;
  if (compiledCache.size >= MAX_CACHE_ENTRIES) {
    const oldest = compiledCache.keys().next().value;
    if (oldest !== undefined) compiledCache.delete(oldest);
  }
  const entry = { source, etag };
  compiledCache.set(key, entry);
  return entry;
}

export const GET: RequestHandler = async ({ params, request }) => {
  try {
    const { source, etag } = getCompiled(params.writeKey, params.beacon);
    if (request.headers.get('if-none-match') === etag) {
      return new Response(null, {
        status: 304,
        headers: { etag, 'cache-control': CACHE_CONTROL }
      });
    }
    return new Response(source, {
      headers: {
        'content-type': 'text/javascript; charset=utf-8',
        'cache-control': CACHE_CONTROL,
        'x-content-type-options': 'nosniff',
        etag
      }
    });
  } catch {
    return new Response('Invalid first-party tracker path.', {
      status: 400,
      headers: { 'content-type': 'text/plain; charset=utf-8' }
    });
  }
};
