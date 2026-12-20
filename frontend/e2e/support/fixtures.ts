import { randomUUID } from 'node:crypto';
import { writeFile } from 'node:fs/promises';
import { test as base, expect, type APIRequestContext, type Page } from '@playwright/test';
import { BrowserGuard } from './diagnostics.ts';
import { sanitizeUrl } from './sanitize.ts';
import { collectBody, seedPlan, type SeedPlan, type SeedSite } from './seed.ts';

export interface Account {
  email: string;
  password: string;
  token: string;
}

export interface SeededSite extends SeedSite {
  id: string;
  writeKey: string;
}

/** Registers a throwaway account through the public API (setup only; sign-in goes through the UI). */
export async function registerAccount(request: APIRequestContext): Promise<Account> {
  const email = `e2e-${randomUUID()}@example.test`;
  const password = randomUUID();
  const response = await request.post('/api/auth/register', { data: { email, password, name: 'E2E Runner' } });
  expect(response.status(), 'register disposable account').toBe(201);
  const body = (await response.json()) as { token?: string; accessToken?: string };
  const token = body.accessToken ?? body.token;
  expect(token, 'register returns a session token').toBeTruthy();
  return { email, password, token: token! };
}

/** Creates the plan's sites for an account, allowing collection only from the app's own origin. */
export async function createSites(request: APIRequestContext, account: Account, plan: SeedPlan, origin: string) {
  const sites: SeededSite[] = [];
  for (const site of plan.sites) {
    const response = await request.post('/api/sites', {
      headers: { authorization: `Bearer ${account.token}` },
      data: { name: site.name, domain: site.domain, timezone: 'UTC', allowedOrigins: [origin], retentionDays: 30 }
    });
    expect(response.status(), `create site ${site.domain}`).toBeLessThan(300);
    const body = (await response.json()) as { id: string; writeKey?: string; write_key?: string };
    const writeKey = body.writeKey ?? body.write_key;
    expect(writeKey, 'site response includes its write key').toBeTruthy();
    sites.push({ ...site, id: body.id, writeKey: writeKey! });
  }
  return sites;
}

/** Signs in through the real login form, so the browser's own fetch carries the credentials. */
export async function signIn(page: Page, account: Pick<Account, 'email' | 'password'>) {
  await page.goto('/login');
  await page.getByLabel('Email address').fill(account.email);
  await page.getByLabel('Password', { exact: true }).fill(account.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page).toHaveURL(/\/app(?:[/?#]|$)/);
}

/**
 * Sends a site's events with the page's native `fetch`, as the tracker would, so ingestion
 * crosses Caddy, the Origin allowlist, bot classification and storage exactly like production.
 */
export async function ingest(page: Page, site: SeededSite, origin: string) {
  const bodies = site.events.map((event) => collectBody(event, origin));
  const statuses = await page.evaluate(
    async ({ key, items }) => {
      const out: number[] = [];
      for (const item of items) {
        const response = await fetch(`/api/collect/${key}`, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(item)
        });
        out.push(response.status);
      }
      return out;
    },
    { key: site.writeKey, items: bodies }
  );
  expect(statuses.every((status) => status >= 200 && status < 300), `collect statuses ${statuses.join(',')}`).toBe(true);
}

type Fixtures = {
  guard: BrowserGuard;
  origin: string;
  account: Account;
  plan: SeedPlan;
};

export const test = base.extend<Fixtures>({
  origin: async ({ baseURL }, use) => {
    if (!baseURL) throw new Error('Set E2E_BASE_URL to the production stack, e.g. http://127.0.0.1:8080');
    await use(new URL(baseURL).origin);
  },
  plan: async ({ browserName }, use, testInfo) => {
    await use(seedPlan(`${browserName}-${testInfo.workerIndex}-${randomUUID().slice(0, 8)}`));
  },
  account: async ({ request }, use) => {
    await use(await registerAccount(request));
  },
  // Attached to every page automatically: any browser exception, console error, API error or
  // failed request fails the test, and a sanitized report is kept.
  guard: [
    async ({ page }, use, testInfo) => {
      const guard = new BrowserGuard(page);
      await use(guard);
      const failures = guard.failures();
      const failed = testInfo.status !== testInfo.expectedStatus || failures.length > 0;
      if (failed) {
        const path = testInfo.outputPath('diagnostics.json');
        const report = {
          test: testInfo.titlePath,
          project: testInfo.project.name,
          status: testInfo.status,
          url: sanitizeUrl(page.url()),
          errorCount: testInfo.errors.length,
          ...guard.report()
        };
        await writeFile(path, JSON.stringify(report, null, 2));
      }
      expect(failures, 'browser exceptions, console errors or failed API requests').toEqual([]);
    },
    { auto: true }
  ]
});

export { expect };
