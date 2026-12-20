import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { sanitizeUrl } from '../e2e/support/sanitize.ts';
import { seedPlan, expectedTotals, collectBody } from '../e2e/support/seed.ts';
import { BrowserGuard, type GuardedPage } from '../e2e/support/diagnostics.ts';

const root = join(process.cwd(), '..');
const read = (path: string) => readFileSync(join(root, path), 'utf8');

describe('E2E diagnostics sanitizer', () => {
  it('drops arbitrary secrets and malformed URLs without recursing', () => {
    expect(sanitizeUrl('https://user:secret@localhost/api/sites?other=secret')).toBe('/api/sites');
    expect(sanitizeUrl('http://[')).toBe('[unknown]');
  });
  it('omits write keys, query parameters, fragments and unrecognized paths', () => {
    expect(sanitizeUrl('/api/collect/private?email=a%40b.test#secret')).toBe('/api/collect/[redacted]');
    expect(sanitizeUrl('/api/sites/1/stream?token=secret')).toBe('/api/sites/[redacted]/stream');
  });
});

describe('E2E seed plan', () => {
  const plan = seedPlan('run-1');

  it('uses two disposable sites on a reserved test domain', () => {
    expect(plan.sites).toHaveLength(2);
    for (const site of plan.sites) {
      expect(site.domain).toMatch(/\.example\.test$/);
      expect(site.domain).toContain('run-1');
    }
    expect(new Set(plan.sites.map((site) => site.domain)).size).toBe(2);
  });

  it('mixes people page views, custom events and automated page views', () => {
    const events = plan.sites.flatMap((site) => site.events);
    expect(events.some((event) => event.kind === 'pageview' && !event.automated)).toBe(true);
    expect(events.some((event) => event.kind === 'custom')).toBe(true);
    expect(events.some((event) => event.kind === 'pageview' && event.automated)).toBe(true);
  });

  it('derives totals: custom events never count as page views; bots only under All traffic', () => {
    const [primary, secondary] = plan.sites;
    const people = expectedTotals(primary, 'human');
    const all = expectedTotals(primary, 'all');
    const humanViews = primary.events.filter((e) => e.kind === 'pageview' && !e.automated).length;
    const botViews = primary.events.filter((e) => e.kind === 'pageview' && e.automated).length;
    expect(people.pageViews).toBe(humanViews);
    expect(all.pageViews).toBe(humanViews + botViews);
    expect(all.pageViews).toBeGreaterThan(people.pageViews);
    expect(people.pages.reduce((sum, row) => sum + row.views, 0)).toBe(people.pageViews);
    expect(expectedTotals(secondary, 'human').pageViews).toBeGreaterThan(0);
  });

  it('builds collect bodies that flag automation through the tracker webdriver field', () => {
    const [site] = plan.sites;
    const origin = 'http://127.0.0.1:4173';
    const human = site.events.find((e) => e.kind === 'pageview' && !e.automated)!;
    const bot = site.events.find((e) => e.automated)!;
    const custom = site.events.find((e) => e.kind === 'custom')!;
    expect(collectBody(human, origin)).toMatchObject({ name: 'pageview', webdriver: false });
    expect(collectBody(bot, origin)).toMatchObject({ name: 'pageview', webdriver: true });
    expect(collectBody(custom, origin).name).not.toBe('pageview');
    expect(collectBody(human, origin).url.startsWith(origin)).toBe(true);
    // Privacy default: seeded URLs carry a sensitive parameter that ingestion must redact.
    expect(plan.sites.some((s) => s.events.some((e) => /[?&]email=/.test(e.path)))).toBe(true);
  });
});

class FakePage implements GuardedPage {
  handlers = new Map<string, Array<(arg: never) => void>>();
  on(event: string, handler: (arg: never) => void) {
    this.handlers.set(event, [...(this.handlers.get(event) ?? []), handler]);
    return this;
  }
  emit(event: string, arg: unknown) {
    for (const handler of this.handlers.get(event) ?? []) handler(arg as never);
  }
}

describe('E2E browser guard', () => {
  it('records nothing for a clean page', () => {
    const page = new FakePage();
    const guard = new BrowserGuard(page);
    page.emit('console', { type: () => 'log', text: () => 'hello' });
    page.emit('response', { status: () => 200, url: () => 'http://x/api/sites', request: () => ({ method: () => 'GET' }) });
    expect(guard.failures()).toEqual([]);
  });

  it('fails on uncaught exceptions, console errors, 5xx responses and failed requests, sanitized', () => {
    const page = new FakePage();
    const guard = new BrowserGuard(page);
    page.emit('pageerror', new Error('boom for e2e-1@example.test'));
    page.emit('console', { type: () => 'error', text: () => 'Bearer abc.def.ghi rejected' });
    page.emit('response', {
      status: () => 502,
      url: () => 'http://x/api/collect/0b6f3a52-8e4c-4c0e-9d0c-3a1f2b9e7c11',
      request: () => ({ method: () => 'POST' })
    });
    page.emit('requestfailed', {
      url: () => 'http://x/api/sites?token=zzz',
      method: () => 'GET',
      failure: () => ({ errorText: 'net::ERR_FAILED' })
    });
    const failures = guard.failures();
    expect(failures.map((f) => f.kind)).toEqual(['pageerror', 'console', 'response', 'requestfailed']);
    const json = JSON.stringify(guard.report());
    expect(json).not.toContain('e2e-1@example.test');
    expect(json).not.toContain('abc.def.ghi');
    expect(json).not.toContain('0b6f3a52-8e4c-4c0e-9d0c-3a1f2b9e7c11');
    expect(json).not.toContain('zzz');
  });

  it('ignores aborted navigation requests and allows explicitly expected statuses', () => {
    const page = new FakePage();
    const guard = new BrowserGuard(page);
    guard.allowStatus(401, /\/api\/auth\/login$/);
    page.emit('requestfailed', { url: () => 'http://x/a', method: () => 'GET', failure: () => ({ errorText: 'NS_BINDING_ABORTED' }) });
    page.emit('requestfailed', { url: () => 'http://x/b', method: () => 'GET', failure: () => ({ errorText: 'net::ERR_ABORTED' }) });
    page.emit('console', { type: () => 'error', text: () => 'Failed to load resource: the server responded with a status of 401 ()' });
    page.emit('response', { status: () => 401, url: () => 'http://x/api/auth/login', request: () => ({ method: () => 'POST' }) });
    page.emit('response', { status: () => 401, url: () => 'http://x/api/sites', request: () => ({ method: () => 'GET' }) });
    expect(guard.failures().map((f) => f.kind)).toEqual(['response']);
  });
});

// The image build copies only frontend/ (.github is in .dockerignore); the web CI job runs this
// from the full checkout, where it is enforced.
const hasWorkflow = existsSync(join(root, '.github/workflows/ci.yml'));

describe.skipIf(!hasWorkflow)('Production-build browser CI contract', () => {
  // Skipped suites are still collected, so only read files that are present.
  const config = hasWorkflow ? read('frontend/e2e/playwright.config.ts') : '';
  const pkg = hasWorkflow ? JSON.parse(read('frontend/e2e/package.json')) : {};
  const ci = hasWorkflow ? read('.github/workflows/ci.yml') : '';

  it('runs Chromium, Firefox and WebKit against an explicit base URL, never a dev server', () => {
    for (const name of ['chromium', 'firefox', 'webkit']) expect(config).toContain(`name: '${name}'`);
    expect(config).toContain('E2E_BASE_URL');
    expect(config).not.toMatch(/webServer/);
  });

  it('keeps raw traces, videos and HAR files off, since they would hold tokens', () => {
    expect(config).toMatch(/trace:\s*'off'/);
    expect(config).toMatch(/video:\s*'off'/);
    expect(config).not.toMatch(/recordHar/);
  });

  it('pins Playwright exactly', () => {
    expect(pkg.devDependencies['@playwright/test']).toMatch(/^\d+\.\d+\.\d+$/);
  });

  it('keeps browsers off release runners and checks PRs and main independently', () => {
    expect(ci).not.toMatch(/playwright|frontend\/e2e/i);
    const workflow = read('.github/workflows/e2e.yml');
    expect(workflow).toMatch(/^  pull_request:$/m);
    expect(workflow).toMatch(/push:\s+branches: \[main\]/);
    expect(workflow).toMatch(/permissions:\s+contents: read/);
    expect(workflow).toContain('persist-credentials: false');
    expect(workflow).toContain('runs-on: ubuntu-24.04');
    expect(workflow).not.toMatch(/pull_request_target|self-hosted|secrets\.|: write|continue-on-error|pass-with-no-tests|\|\| true/i);
  });

  it('tests an isolated production build and keeps sanitized diagnostics on failure', () => {
    const smoke = read('.github/workflows/e2e.yml');
    expect(smoke).toContain('COMPOSE_PROJECT_NAME: slimlytics-e2e-${{ github.run_id }}-${{ github.run_attempt }}');
    expect(smoke).toContain('HTTP_PORT: "0"');
    expect(smoke).toContain('./scripts/generate-env.sh');
    expect(smoke).toContain('docker compose up -d --build --wait');
    expect(smoke).toContain('playwright install --with-deps');
    expect(smoke).toMatch(/E2E_BASE_URL=.*127\.0\.0\.1/);
    expect(smoke).toContain('--project=chromium --project=firefox --project=webkit');
    expect(smoke).toContain('--reporter=./reporter.ts');
    expect(smoke).toMatch(/if: failure\(\)\s+uses: actions\/upload-artifact@[a-f0-9]{40}/);
    expect(smoke).toContain('path: frontend/e2e/test-results/**/diagnostics.json');
    expect(smoke).toMatch(/if: always\(\)\s+run: docker compose down -v/);
    // The browser run happens before Compose is torn down.
    expect(smoke.indexOf('npx playwright test')).toBeGreaterThan(smoke.indexOf('docker compose up'));
    expect(smoke.indexOf('npx playwright test')).toBeLessThan(smoke.indexOf('docker compose down -v'));
  });
});
