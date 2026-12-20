/**
 * Authenticated deployment smoke checks: configuration and response assertions. Pure functions,
 * so the rules are unit-tested by Vitest without a browser or a deployment.
 *
 * The smoke signs in as a dedicated synthetic account that can view exactly one `.example.test`
 * site and nothing else. It refuses to continue with any account that looks like a real one.
 */
import { collectBody } from './seed.ts';

export const SMOKE_ENV = [
  'SMOKE_BASE_URL',
  'SMOKE_EXPECTED_REVISION',
  'SMOKE_EMAIL',
  'SMOKE_PASSWORD',
  'SMOKE_SITE_ID'
] as const;

export interface SmokeConfig {
  baseURL: string;
  revision: string;
  email: string;
  password: string;
  siteId: string;
}

const REVISION = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const LOOPBACK = new Set(['127.0.0.1', 'localhost', '[::1]']);

/** Validates the environment. Errors name variables, never values (one of them is a password). */
export function smokeConfig(env: Record<string, string | undefined>): SmokeConfig {
  const missing = SMOKE_ENV.filter((name) => !env[name]?.trim());
  if (missing.length) throw new Error(`Deployment smoke is missing configuration: ${missing.join(', ')}`);
  const problems: string[] = [];

  const base = env.SMOKE_BASE_URL!.trim();
  let baseURL = '';
  try {
    const url = new URL(base);
    const secure = url.protocol === 'https:' || (url.protocol === 'http:' && LOOPBACK.has(url.hostname));
    if (!secure || url.username || url.password || url.pathname !== '/' || url.search || url.hash)
      problems.push('SMOKE_BASE_URL must be an HTTPS origin (plain HTTP only on loopback)');
    baseURL = url.origin;
  } catch {
    problems.push('SMOKE_BASE_URL is not a URL');
  }
  if (!/^smoke(?:-[a-z0-9-]+)?@example\.test$/.test(env.SMOKE_EMAIL!.trim()))
    problems.push('SMOKE_EMAIL must be a reserved smoke fixture address');
  const revision = env.SMOKE_EXPECTED_REVISION!.trim();
  if (!REVISION.test(revision)) problems.push('SMOKE_EXPECTED_REVISION must be a full lowercase git commit id');
  const siteId = env.SMOKE_SITE_ID!.trim();
  if (!UUID.test(siteId)) problems.push('SMOKE_SITE_ID must be a site UUID');
  if (problems.length) throw new Error(`Deployment smoke configuration is invalid: ${problems.join('; ')}`);

  return { baseURL, revision, email: env.SMOKE_EMAIL!.trim(), password: env.SMOKE_PASSWORD!, siteId };
}

/** `/health` must name exactly the release that was deployed; a 200 alone proves nothing. */
export function assertRevision(health: unknown, expected: string) {
  const body = (health ?? {}) as { status?: unknown; revision?: unknown };
  if (body.status !== 'ok') throw new Error(`/health status is ${JSON.stringify(body.status)}, expected "ok"`);
  if (body.revision !== expected)
    throw new Error(`Deployed revision is ${JSON.stringify(body.revision ?? null)}, expected ${expected}`);
}

interface SiteSummary {
  id: string;
  domain: string;
  timezone?: string;
  allowedOrigins?: string[];
  canManageKeys?: boolean;
  serverWriteKey?: string;
  proxyKey?: string;
}

/** Least privilege: a non-admin account that can see only the synthetic fixture site. */
export function assertFixtureScope(me: unknown, sites: SiteSummary[], siteId: string, origin: string) {
  if ((me as { isAdmin?: unknown } | null)?.isAdmin !== false)
    throw new Error('Smoke account must be a non-admin synthetic account');
  if (sites.length !== 1)
    throw new Error(`Smoke account must see exactly one site (sees ${sites.length}); use a dedicated synthetic account`);
  const [site] = sites;
  if (site.id !== siteId) throw new Error('Smoke account site does not match SMOKE_SITE_ID');
  if (site.canManageKeys !== false || 'serverWriteKey' in site || 'proxyKey' in site)
    throw new Error('Smoke fixture must have viewer access only');
  if (site.timezone !== 'UTC' || site.allowedOrigins?.length !== 1 || site.allowedOrigins[0] !== origin)
    throw new Error('Expected UTC and only the deployment origin');
  if (!/\.example\.test$/.test(site.domain))
    throw new Error('Smoke fixture site must use a reserved *.example.test domain');
}

export function assertRollup(data: unknown, siteId: string, views: number) {
  const row = Array.isArray(data) && data.length === 1 ? data[0] : null;
  if (row?.siteId !== siteId || row.views !== views || !Number.isSafeInteger(row.visitors?.current)
      || row.visitors.current < 0 || row.trend?.length !== 1 || row.trend[0]?.pageViews !== views)
    throw new Error('Workspace summary does not match the fixture overview');
}

const METRICS = ['views', 'visitors', 'sessions', 'events'] as const;

/** The overview response must carry real numbers, and at least the smoke's own page views. */
export function assertSummary(overview: unknown, minimumViews: number) {
  if (!overview || typeof overview !== 'object') throw new Error('Overview response is not an object');
  const body = overview as Record<string, unknown>;
  for (const name of METRICS) {
    const current = (body[name] as { current?: unknown } | undefined)?.current;
    if (!Number.isInteger(current) || (current as number) < 0)
      throw new Error(`Overview ${name}.current is not a non-negative integer`);
  }
  const views = (body.views as { current: number }).current;
  if (views < minimumViews) throw new Error(`Overview views.current is ${views}, expected at least ${minimumViews}`);
  if (!Array.isArray(body.trend) || body.trend.length === 0) throw new Error('Overview trend is empty');
}

/**
 * The single marker page view. It carries the tracker's `webdriver` flag, so it is counted as
 * automated traffic: it shows under All traffic but never inflates the People totals.
 */
export function smokeEvent(runId: string, origin: string) {
  const path = `/smoke/${runId.toLowerCase().replace(/[^a-z0-9-]/g, '-')}`;
  return { ...collectBody({ kind: 'pageview', path, automated: true }, origin), title: 'Slimlytics deployment smoke', trackerVersion: 'smoke' };
}
