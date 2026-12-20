import { randomUUID } from 'node:crypto';
import type { APIRequestContext, Locator, Page } from '@playwright/test';
import { expect, signIn, test } from '../support/fixtures.ts';
import { assertFixtureScope, assertRevision, assertRollup, assertSummary, smokeConfig, smokeEvent } from '../support/smoke.ts';

// Authenticated deployment smoke. Reuses the PR suite's sign-in and browser guard (any uncaught
// exception, console error, API 4xx/5xx or failed request fails the run) but signs in as a
// pre-provisioned synthetic fixture instead of registering accounts on the deployment.
const config = smokeConfig(process.env);

const metric = (page: Page, label: string): Locator =>
  page.getByRole('region', { name: 'Key metrics' }).locator('article', { hasText: label }).locator('strong');

type Overview = { views: { current: number } };

async function api<T>(request: APIRequestContext, token: string, path: string): Promise<T> {
  const response = await request.get(path, { maxRedirects: 0, headers: { authorization: `Bearer ${token}` } });
  expect(response.status(), `GET ${path.replace(config.siteId, '{site}')}`).toBe(200);
  return (await response.json()) as T;
}

test('deployed revision, fixture scope, dashboard and summary data', async ({ page, request, origin }) => {
  const run = `${Date.now()}-${randomUUID().slice(0, 8)}`;
  const site = `/api/sites/${config.siteId}`;

  // 1. The exact release is running: /health names the expected commit, and the database is up.
  const health = await request.get('/health', { maxRedirects: 0 });
  expect(health.status()).toBe(200);
  assertRevision(await health.json(), config.revision);
  expect((await request.get('/ready')).status()).toBe(200);

  // 2. Least privilege, before anything is written: a non-admin account that sees only the
  //    synthetic *.example.test site. Anything else aborts the run.
  const login = await request.post('/api/auth/login', { maxRedirects: 0, data: { email: config.email, password: config.password } });
  expect(login.status(), 'fixture sign-in over the API').toBe(200);
  const { accessToken, token: legacy } = (await login.json()) as { accessToken?: string; token?: string };
  const token = (accessToken ?? legacy)!;
  expect(token, 'login returns a session token').toBeTruthy();
  const me = await api<unknown>(request, token, '/api/auth/me');
  const sites = await api<Array<{ id: string; domain: string; writeKey?: string }>>(request, token, '/api/sites');
  assertFixtureScope(me, sites, config.siteId, origin);
  const admin = await request.get('/api/admin/overview', { maxRedirects: 0, headers: { authorization: `Bearer ${token}` } });
  expect(admin.status(), 'fixture account is refused admin data').toBe(403);
  const writeKey = sites[0].writeKey;
  expect(writeKey, 'fixture site exposes its write key to its viewer').toBeTruthy();

  // Sign in before measuring so a slow login cannot straddle the daily boundary.
  await page.context().route('**/*', route => new URL(route.request().url()).origin === origin
    ? route.continue() : route.abort());
  await signIn(page, config);
  const midnight = new Date();
  midnight.setUTCHours(24, 0, 0, 0);
  const untilTomorrow = midnight.getTime() - Date.now();
  if (untilTomorrow < 90_000) {
    test.setTimeout(190_000);
    await new Promise(resolve => setTimeout(resolve, untilTomorrow + 1000));
  }

  // Totals for today (the fixture site is UTC) before the smoke writes anything.
  const today = new Date().toISOString().slice(0, 10);
  const range = `from=${today}&to=${today}`;
  const peopleBefore = (await api<Overview>(request, token, `${site}/overview?${range}`)).views.current;
  const allBefore = (await api<Overview>(request, token, `${site}/overview?${range}&traffic=all`)).views.current;

  // 4. One marker page view through the browser's own fetch, flagged as automation.
  const status = await page.evaluate(
    async ({ key, body }) =>
      (await fetch(`/api/collect/${key}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body)
      })).status,
    { key: writeKey!, body: smokeEvent(run, origin) }
  );
  expect(status, 'marker collect status').toBeLessThan(300);

  // 5. Summary API: real numbers, with exactly the marker added under All traffic…
  await expect
    .poll(async () => (await api<Overview>(request, token, `${site}/overview?${range}&traffic=all`)).views.current)
    .toBe(allBefore + 1);
  assertSummary(await api<unknown>(request, token, `${site}/overview?${range}&traffic=all`), 1);
  // …while People totals are untouched (no polluted metrics).
  const peopleAfter = await api<Overview>(request, token, `${site}/overview?${range}`);
  assertSummary(peopleAfter, 0);
  expect(peopleAfter.views.current, 'People page views unchanged by the smoke').toBe(peopleBefore);

  for (const [suffix, views] of [['', peopleBefore], ['&traffic=all', allBefore + 1]] as const) {
    const rows = await api<unknown>(request, token, `/api/sites/summary?${range}${suffix}`);
    assertRollup(rows, config.siteId, views);
  }

  // 6. The dashboard renders the same numbers the API returned, in both traffic views.
  await page.goto(`/app/${config.siteId}?${range}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Overview');
  await expect(metric(page, 'Page views')).toHaveText(String(peopleBefore));
  await page.getByRole('radio', { name: 'All traffic' }).check();
  await expect(metric(page, 'Page views')).toHaveText(String(allBefore + 1));

  // Put the saved traffic view back so a person using this fixture later sees People.
  await page.evaluate(() => localStorage.removeItem('slimlytics_traffic'));
});
