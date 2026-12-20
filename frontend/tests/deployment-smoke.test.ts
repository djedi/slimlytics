import { randomUUID } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  assertFixtureScope,
  assertRollup,
  assertRevision,
  assertSummary,
  smokeConfig,
  smokeEvent,
  SMOKE_ENV
} from '../e2e/support/smoke.ts';

const root = join(process.cwd(), '..');
const REV = '0123456789abcdef0123456789abcdef01234567';
const SITE = '6f1c1e7a-3b0d-4c55-9a51-1d2b3c4d5e6f';
const valid = {
  SMOKE_BASE_URL: 'https://analytics.example.test',
  SMOKE_EXPECTED_REVISION: REV,
  SMOKE_EMAIL: 'smoke@example.test',
  SMOKE_PASSWORD: randomUUID(),
  SMOKE_SITE_ID: SITE
};

describe('deployment smoke configuration', () => {
  it('accepts a complete configuration', () => {
    expect(smokeConfig(valid)).toEqual({
      baseURL: 'https://analytics.example.test',
      revision: REV,
      email: valid.SMOKE_EMAIL,
      password: valid.SMOKE_PASSWORD,
      siteId: SITE
    });
  });

  it('names every missing variable at once and never echoes a value', () => {
    expect(() => smokeConfig({})).toThrow(new RegExp(SMOKE_ENV.join('.*')));
    try {
      smokeConfig({ ...valid, SMOKE_EMAIL: ' ', SMOKE_SITE_ID: '' });
      expect.unreachable();
    } catch (error) {
      const message = String(error);
      expect(message).toContain('SMOKE_EMAIL');
      expect(message).toContain('SMOKE_SITE_ID');
      expect(message).not.toContain(valid.SMOKE_PASSWORD);
    }
  });

  it.each([
    ['non-fixture email', { SMOKE_EMAIL: 'person@example.com' }],
    ['plain-HTTP remote URL', { SMOKE_BASE_URL: 'http://analytics.example.test' }],
    ['URL with a path', { SMOKE_BASE_URL: 'https://analytics.example.test/app' }],
    ['URL with credentials', { SMOKE_BASE_URL: 'https://u:p@analytics.example.test' }],
    ['abbreviated revision', { SMOKE_EXPECTED_REVISION: REV.slice(0, 12) }],
    ['branch name revision', { SMOKE_EXPECTED_REVISION: 'main' }],
    ['non-UUID site', { SMOKE_SITE_ID: '42' }]
  ])('rejects a %s', (_, override) => {
    expect(() => smokeConfig({ ...valid, ...override })).toThrow(/SMOKE_/);
  });

  it('allows plain HTTP only on loopback (the disposable CI stack)', () => {
    expect(smokeConfig({ ...valid, SMOKE_BASE_URL: 'http://127.0.0.1:8080' }).baseURL).toBe('http://127.0.0.1:8080');
  });
});

describe('deployment smoke assertions', () => {
  it('requires the exact deployed revision, not just a 200', () => {
    expect(() => assertRevision({ status: 'ok', revision: REV }, REV)).not.toThrow();
    expect(() => assertRevision({ status: 'ok' }, REV)).toThrow(/revision/);
    expect(() => assertRevision({ status: 'ok', revision: null }, REV)).toThrow(/revision/);
    expect(() => assertRevision({ status: 'ok', revision: REV.replace('0', 'f') }, REV)).toThrow(/revision/);
    expect(() => assertRevision({ status: 'down', revision: REV }, REV)).toThrow(/status/);
  });

  const site = { id: SITE, domain: 'smoke-fixture.example.test', canManageKeys: false, timezone: 'UTC', allowedOrigins: [valid.SMOKE_BASE_URL] };
  it('requires viewer access and a private collection allowlist', () => {
    for (const override of [{ canManageKeys: true }, { serverWriteKey: 'unexpected' }, { allowedOrigins: ['*'] }])
      expect(() => assertFixtureScope(me, [{ ...site, ...override }], SITE, valid.SMOKE_BASE_URL)).toThrow();
  });
  it('rejects empty, stale and foreign workspace summaries', () => {
    const row = { siteId: SITE, views: 1, visitors: { current: 1 }, trend: [{ pageViews: 1 }] };
    assertRollup([row], SITE, 1);
    for (const bad of [[], [row, row], [{ ...row, views: 0 }], [{ ...row, siteId: 'other' }]])
      expect(() => assertRollup(bad, SITE, 1)).toThrow();
  });
  const me = { isAdmin: false };

  it('accepts only a non-admin account that sees exactly the synthetic site', () => {
    expect(() => assertFixtureScope(me, [site], SITE, valid.SMOKE_BASE_URL)).not.toThrow();
    expect(() => assertFixtureScope({ isAdmin: true }, [site], SITE, valid.SMOKE_BASE_URL)).toThrow(/admin/);
    expect(() => assertFixtureScope({}, [site], SITE, valid.SMOKE_BASE_URL)).toThrow(/admin/);
    expect(() => assertFixtureScope(me, [site, { id: 'x', domain: 'customer.com' }], SITE, valid.SMOKE_BASE_URL)).toThrow(/exactly one/);
    expect(() => assertFixtureScope(me, [], SITE, valid.SMOKE_BASE_URL)).toThrow(/exactly one/);
    expect(() => assertFixtureScope(me, [{ ...site, id: 'other' }], SITE, valid.SMOKE_BASE_URL)).toThrow(/SMOKE_SITE_ID/);
    expect(() => assertFixtureScope(me, [{ ...site, domain: 'customer.com' }], SITE, valid.SMOKE_BASE_URL)).toThrow(/example\.test/);
  });

  const metric = (current: number) => ({ current, previous: 0, changePercent: null });
  const summary = { views: metric(3), visitors: metric(1), sessions: metric(1), events: metric(3), trend: [{}] };

  it('requires real summary numbers covering the marker', () => {
    expect(() => assertSummary(summary, 1)).not.toThrow();
    expect(() => assertSummary({ ...summary, views: metric(0) }, 1)).toThrow(/views/);
    expect(() => assertSummary({ ...summary, visitors: undefined }, 1)).toThrow(/visitors/);
    expect(() => assertSummary({ ...summary, views: { current: '3' } }, 1)).toThrow(/views/);
    expect(() => assertSummary({ ...summary, trend: [] }, 1)).toThrow(/trend/);
    expect(() => assertSummary(null, 1)).toThrow();
  });

  it('marks its event as automation so People totals stay clean, with no personal data', () => {
    const body = smokeEvent('run-1', 'https://analytics.example.test');
    expect(body.name).toBe('pageview');
    expect(body.webdriver).toBe(true);
    expect(body.url).toBe('https://analytics.example.test/smoke/run-1');
    expect(JSON.stringify(body)).not.toMatch(/@|\?/);
  });
});

const hasWorkflow = existsSync(join(root, '.github/workflows/deployment-smoke.yml'));

describe('deployment smoke wrapper', () => {
  const script = join(root, 'scripts/smoke-deployment.sh');

  it('fails visibly, naming each missing variable, before starting a browser', () => {
    const result = spawnSync('bash', [script], { env: { PATH: process.env.PATH }, encoding: 'utf8' });
    expect(result.status).not.toBe(0);
    for (const name of SMOKE_ENV) expect(result.stderr).toContain(name);
    expect(result.stdout + result.stderr).not.toMatch(/Running \d+ test/);
  });

  it('does not echo the password when other configuration is missing', () => {
    const result = spawnSync('bash', [script], {
      env: { PATH: process.env.PATH, SMOKE_PASSWORD: valid.SMOKE_PASSWORD },
      encoding: 'utf8'
    });
    expect(result.status).not.toBe(0);
    expect(result.stdout + result.stderr).not.toContain(valid.SMOKE_PASSWORD);
  });
});

describe('deployment smoke CI contract', () => {
  const read = (path: string) => readFileSync(join(root, path), 'utf8');
  const workflow = hasWorkflow ? read('.github/workflows/deployment-smoke.yml') : '';
  const e2e = hasWorkflow ? read('.github/workflows/e2e.yml') : '';
  const compose = hasWorkflow ? read('compose.yaml') : '';
  const deploy = hasWorkflow ? read('scripts/deploy-production.sh') : '';

  it('runs only on demand, with read-only token and environment-scoped fixture credentials', () => {
    expect(workflow).toMatch(/^  workflow_dispatch:$/m);
    expect(workflow).not.toMatch(/pull_request|push:|schedule:/);
    expect(workflow).toMatch(/permissions:\s+contents: read/);
    expect(workflow).toContain('environment: deployment-smoke');
    expect(workflow).toContain('persist-credentials: false');
    expect(workflow).toContain('./scripts/smoke-deployment.sh');
    expect(workflow).not.toMatch(/: write|continue-on-error|\|\| true|retries/i);
  });

  it('exercises the smoke itself against the disposable stack on every PR', () => {
    expect(e2e).toContain('SLIMLYTICS_REVISION: ${{ github.sha }}');
    expect(e2e).toContain('node scripts/provision-smoke-fixture.mjs');
    expect(e2e).toContain('./scripts/smoke-deployment.sh');
    expect(e2e.indexOf('smoke-deployment.sh')).toBeLessThan(e2e.indexOf('docker compose down -v'));
  });

  it('passes the revision into the backend and verifies it after a production deploy', () => {
    expect(compose).toContain('path: .deploy-revision.env');
    expect(read('compose.ci.yaml')).toContain('SLIMLYTICS_REVISION: ${SLIMLYTICS_REVISION:-}');
    expect(deploy).toMatch(/SLIMLYTICS_REVISION="\$revision"/);
    expect(deploy).toContain("EXPECTED_REVISION");
  });
});
