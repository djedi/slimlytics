import type { Locator, Page } from '@playwright/test';
import { BrowserGuard } from '../support/diagnostics.ts';
import { createSites, expect, ingest, registerAccount, signIn, test, type SeededSite } from '../support/fixtures.ts';
import { expectedTotals } from '../support/seed.ts';

const metric = (page: Page, label: string): Locator =>
  page.getByRole('region', { name: 'Key metrics' }).locator('article', { hasText: label }).locator('strong');
const workspaceTotal = (page: Page, label: string): Locator =>
  page.getByRole('region', { name: 'Workspace totals' }).locator('div', { hasText: label }).locator('strong');
const reportViews = (page: Page, path: string): Locator =>
  page
    .locator('tr', { has: page.locator('.report-label', { hasText: new RegExp(`^${path.replace(/[/.]/g, '\\$&')}$`) }) })
    .locator('td.numeric strong');

/** UTC date `days` before today; seeded sites use UTC. */
const utcDate = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString().slice(0, 10);

test.describe('production build: ingestion to rendered totals', () => {
  test('login, ingest, rollup, drilldown, date and traffic filters', async ({ page, request, account, plan, origin }) => {
    const sites = await createSites(request, account, plan, origin);
    const [primary, secondary] = sites as [SeededSite, SeededSite];
    const people = expectedTotals(primary, 'human');
    const everything = expectedTotals(primary, 'all');
    const workspaceViews = sites.reduce((sum, site) => sum + expectedTotals(site, 'human').pageViews, 0);

    await signIn(page, account);
    for (const site of sites) await ingest(page, site, origin);

    // Rollup: the workspace totals add up both sites, people only.
    await page.goto('/app');
    await expect(workspaceTotal(page, 'Page views')).toHaveText(String(workspaceViews));

    // Drill into the primary site from its card.
    await page.locator(`a.site-card-v2[href*="${primary.id}"]`).click();
    await expect(page).toHaveURL(`/app/${primary.id}`);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Overview');
    await expect(metric(page, 'Page views')).toHaveText(String(people.pageViews));
    await expect(metric(page, 'Visitors')).toHaveText('1');

    // Traffic filter: automated page views appear only under All traffic, then go again.
    await page.getByRole('radio', { name: 'All traffic' }).check();
    await expect(page.getByText('Not just people.')).toBeVisible();
    await expect(metric(page, 'Page views')).toHaveText(String(everything.pageViews));
    await page.getByRole('button', { name: 'Show people only' }).click();
    await expect(metric(page, 'Page views')).toHaveText(String(people.pageViews));

    // Date filter through the picker: the last 7 days still holds today's events.
    await page.getByRole('button', { name: /^Date range:/ }).click();
    await page.getByRole('group', { name: 'Shortcuts' }).getByRole('button', { name: /^Last 7 days/ }).click();
    await expect(page).toHaveURL(/days=7/);
    await expect(metric(page, 'Page views')).toHaveText(String(people.pageViews));

    // Date filter through a shared link: a window that ends before today is empty.
    await page.goto(`/app/${primary.id}?from=${utcDate(8)}&to=${utcDate(2)}`);
    await expect(metric(page, 'Page views')).toHaveText('0');

    // Pages report: per-path counts, and the seeded email never appears in the UI.
    await page.goto(`/app/${primary.id}/pages`);
    for (const row of people.pages)
      await expect(reportViews(page, row.path)).toHaveText(String(row.views));
    await expect(page.locator('body')).not.toContainText('person@example.test');
    await expect(page.locator('body')).not.toContainText('person%40example.test');

    // The secondary site's totals are its own.
    await page.goto(`/app/${secondary.id}`);
    await expect(metric(page, 'Page views')).toHaveText(String(expectedTotals(secondary, 'human').pageViews));
  });
});

test.describe('failure paths and permissions', () => {
  test('a wrong password is refused without leaving the login page', async ({ page, account, guard }) => {
    guard.allowStatus(401, /\/api\/auth\/login$/);
    await page.goto('/login');
    await page.getByLabel('Email address').fill(account.email);
    await page.getByLabel('Password', { exact: true }).fill(`${account.password}-wrong`);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(page.getByRole('alert')).toBeVisible();
    await expect(page).toHaveURL(/\/login/);
  });

  test('the dashboard sends signed-out visitors to login', async ({ page }) => {
    await page.goto('/app');
    await expect(page).toHaveURL(/\/login/);
  });

  test("another account's site is neither listed nor readable", async ({ page, request, account, plan, origin }) => {
    const [foreign] = await createSites(request, account, plan, origin);
    const other = await registerAccount(request);
    const read = await request.get(`/api/sites/${foreign.id}`, {
      headers: { authorization: `Bearer ${other.token}` }
    });
    expect([403, 404]).toContain(read.status());

    await signIn(page, other);
    await page.goto(`/app/${foreign.id}`);
    await expect(page.getByRole('heading', { name: 'No sites yet' })).toBeVisible();
    await expect(page.locator('body')).not.toContainText(foreign.domain);
  });

  test('collection from an origin outside the allowlist is rejected', async ({ request, account, plan, origin }) => {
    const [site] = await createSites(request, account, plan, origin);
    const response = await request.post(`/api/collect/${site.writeKey}`, {
      headers: { origin: 'https://not-allowed.example.test' },
      data: { name: 'pageview', url: 'https://not-allowed.example.test/' }
    });
    expect(response.status()).toBe(403);
  });

  test('the guard catches an uncaught browser exception', async ({ context }) => {
    // A separate page, so the deliberate exception is asserted here instead of failing the test.
    const probe = await context.newPage();
    const guard = new BrowserGuard(probe);
    await probe.goto('/login');
    await probe.evaluate(() => setTimeout(() => { throw new Error('e2e injected failure'); }));
    await expect.poll(() => guard.failures().map((failure) => failure.kind)).toContain('pageerror');
    await probe.close();
  });
});
