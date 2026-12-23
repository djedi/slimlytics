import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

// The built tracker on a synthetic responsive page: the same element must land in the same grid
// cell at every screen width and scroll position, and nothing but bins may leave the page.
const tracker = readFileSync(new URL('../../../tracker/dist/slimlytics.js', import.meta.url), 'utf8');
const ORIGIN = 'https://site.test';

const VIEWPORTS = [
  { viewport: 'mobile', width: 390, height: 780, page: 4000 },
  { viewport: 'tablet', width: 820, height: 1100, page: 3200 },
  { viewport: 'desktop', width: 1440, height: 900, page: 2400 },
  { viewport: 'wide', width: 1920, height: 1000, page: 2400 }
];

const html = (writeKey: string, secret: string) => `<!doctype html><title>${secret}</title>
<style>
  * { box-sizing: border-box } html, body { margin: 0 }
  main { position: relative; height: 4000px }
  @media (min-width: 768px) { main { height: 3200px } }
  @media (min-width: 1024px) { main { height: 2400px } }
  header { position: fixed; top: 0; left: 0; right: 0; height: 40px; z-index: 1; background: #ddd }
  header a { position: absolute; left: 0; width: 60px; height: 40px }
  .at { position: absolute; left: 52%; width: 6%; height: 40px }
  #hero { top: 12% } #footer { top: 97% } form { position: absolute; top: 30% }
</style>
<header><a>Home</a></header>
<main><a class="at" id="hero">${secret}</a><form><input value="${secret}"></form><a class="at" id="footer">Contact</a></main>
<script src="/t.js" data-write-key="${writeKey}" data-endpoint="/collect" data-heatmap-pages="/pricing" data-heatmap-sample="1"></script>`;

async function open(page: Page, size: { width: number; height: number }, path = '/pricing') {
  const secret = randomUUID();
  const reports: string[] = [];
  // Automated browsers are never recorded; stand in for a person's browser.
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'webdriver', { get: () => false }));
  await page.route(`${ORIGIN}/**`, (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === '/t.js') return route.fulfill({ contentType: 'text/javascript', body: tracker });
    if (pathname.startsWith('/collect')) {
      const body = route.request().postData() ?? '';
      if (JSON.parse(body).name === '$heatmap') reports.push(body);
      return route.fulfill({ status: 202, body: '' });
    }
    return route.fulfill({ contentType: 'text/html', body: html(randomUUID(), secret) });
  });
  await page.setViewportSize(size);
  await page.goto(`${ORIGIN}${path}?email=${secret}`);
  const hide = () => page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  return { secret, reports, hide };
}

for (const size of VIEWPORTS) {
  test(`clicks align on ${size.viewport}`, async ({ page }) => {
    const { secret, reports, hide } = await open(page, size);
    await page.locator('#hero').click();
    await page.locator('input').click();
    await page.locator('#footer').click();
    await page.locator('header a').click();
    await hide();
    await expect.poll(() => reports.length).toBe(1);
    expect(JSON.parse(reports[0])).toEqual({
      name: '$heatmap',
      url: `${ORIGIN}/pricing`,
      // Fixed header (row 0), hero (row 2) and footer (row 19); the form click is missing.
      properties: { viewport: size.viewport, clicks: '0,25,195', depth: 19 }
    });
    expect(reports[0]).not.toContain(secret);
  });

  test(`an unscrolled ${size.viewport} view reaches only its first screen`, async ({ page }) => {
    const { reports, hide } = await open(page, size);
    await hide();
    await expect.poll(() => reports.length).toBe(1);
    expect(JSON.parse(reports[0]).properties).toEqual({
      viewport: size.viewport, clicks: '', depth: Math.ceil((size.height / size.page) * 20) - 1
    });
  });
}

test('pages that are not listed send no heatmap', async ({ page }) => {
  const { reports, hide } = await open(page, VIEWPORTS[2], '/about');
  await page.locator('#hero').click();
  await hide();
  await page.waitForTimeout(300);
  expect(reports).toEqual([]);
});
