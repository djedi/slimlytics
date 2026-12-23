import { randomUUID } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';

// The built dashboard with synthetic API answers: the Insights panel and the settings card.
const site = {
  id: randomUUID(), name: 'Example', domain: 'example.test', timezone: 'UTC', allowedOrigins: ['https://example.test'],
  retentionDays: 365, writeKey: randomUUID(), canManageKeys: true, antiAdblockServer: 'caddy', antiAdblockJsPath: '/abcdef.js',
  antiAdblockBeaconPath: '/abcdef', iconMode: 'initials', internalDomains: [], excludedPaths: [], heatmapPaths: ['/', '/pricing']
};
const cell = (row: number, column: number, views: number) => ({ row, column, views });
const heatmap = {
  from: '2026-12-01', to: '2026-12-07', pages: site.heatmapPaths, path: '/pricing', viewport: 'desktop',
  viewports: ['mobile', 'tablet', 'desktop', 'wide'].map((viewport) => ({ viewport, views: viewport === 'desktop' ? 240 : null })),
  columns: 10, rows: 20, minViews: 20, minCount: 5, retentionDays: 90, sufficient: true, views: 240,
  clicks: [cell(0, 0, 25), cell(0, 8, 60), cell(2, 4, 90), cell(2, 5, 145), cell(6, 1, 20), cell(6, 4, 75), cell(6, 5, 70), cell(6, 8, 35), cell(12, 5, 10), cell(19, 2, 5)],
  clicksWithheld: true,
  scroll: Array.from({ length: 20 }, (_, row) => ({ row, views: row < 7 ? 240 : Math.max(0, 240 - (row - 6) * 15) || null }))
};

async function open(page: Page, view: string) {
  const saved: unknown[] = [];
  await page.addInitScript((token) => localStorage.setItem('slimlytics_token', token), randomUUID());
  await page.route('**/api/**', (route) => {
    const { pathname } = new URL(route.request().url());
    const json = (body: unknown, status = 200) => route.fulfill({ status, json: body });
    if (pathname.endsWith('/auth/me')) return json({ id: randomUUID(), email: `${randomUUID()}@example.test` });
    if (pathname.endsWith('/api/sites')) return json([site]);
    if (pathname.endsWith('/heatmaps')) return json(heatmap);
    if (pathname.endsWith('/heatmap-pages')) {
      saved.push(route.request().postDataJSON());
      return json({ ...site, heatmapPaths: route.request().postDataJSON().paths });
    }
    return json({ error: 'not part of this fixture' }, 404);
  });
  await page.goto(`/app/${site.id}/${view}`);
  return saved;
}

test('shows the thresholded heatmap in Insights', async ({ page }, info) => {
  await open(page, 'insights');
  const panel = page.getByRole('region', { name: 'Heatmaps' });
  await expect(panel.getByRole('table', { name: 'Most clicked areas' })).toBeVisible();
  await expect(panel.locator('.grid .cell[data-step]')).toHaveCount(heatmap.clicks.length);
  await page.setViewportSize({ width: 1280, height: 1600 });
  await panel.screenshot({ path: info.outputPath('heatmap-light.png') });
  await page.emulateMedia({ colorScheme: 'dark' });
  await panel.screenshot({ path: info.outputPath('heatmap-dark.png') });
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await panel.evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
});

test('turns heatmaps off from Settings', async ({ page }, info) => {
  const saved = await open(page, 'settings');
  const card = page.locator('.heatmap-settings');
  await expect(card.getByText('data-heatmap-pages="/,/pricing" data-heatmap-sample="0.1"')).toBeVisible();
  await card.screenshot({ path: info.outputPath('heatmap-settings.png') });
  page.once('dialog', (dialog) => void dialog.accept());
  await card.getByRole('button', { name: 'Turn off and delete data' }).click();
  await expect(card.getByRole('status')).toContainText('Heatmaps are off');
  expect(saved).toEqual([{ paths: [] }]);
});
