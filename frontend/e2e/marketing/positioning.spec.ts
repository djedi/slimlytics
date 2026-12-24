import { randomBytes, randomUUID } from 'node:crypto';
import { createServer, request as forward } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, test, type Page } from '@playwright/test';

interface SentEvent { name: string; url: string; properties?: Record<string, unknown> }

/**
 * A stand-in for the production reverse proxy (docker/Caddyfile.production): the app plus the
 * first-party tracker and beacon routes, recording what the real tracker sends. A real server,
 * because request interception misses the keepalive requests a page sends while it unloads.
 */
const tracked = test.extend<{ site: { origin: string; sent: SentEvent[] } }>({
  site: async ({ baseURL }, use) => {
    const beacon = `/${randomBytes(6).toString('hex')}`;
    const writeKey = randomUUID();
    const sent: SentEvent[] = [];
    const server = createServer((request, response) => {
      if (request.url === beacon) {
        let body = '';
        request.on('data', (chunk) => (body += chunk)).on('end', () => {
          const { name, url, properties } = JSON.parse(body);
          sent.push({ name, url, properties });
          response.writeHead(202).end();
        });
        return;
      }
      const path = request.url === '/5186630f9a8b.js' ? `/p/${writeKey}${beacon}` : request.url;
      const upstream = forward(new URL(path!, baseURL), { method: request.method, headers: request.headers }, (answer) => {
        response.writeHead(answer.statusCode!, answer.headers);
        answer.pipe(response);
      });
      upstream.on('error', () => response.destroy());
      request.pipe(upstream);
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    await use({ origin: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, sent });
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  }
});
const clicks = (sent: SentEvent[]) => sent.filter((event) => event.name === 'cta_click').map((event) => event.properties ?? {});

/** Text whose contrast is below WCAG AA. Gradients are judged against `fallback`. */
const lowContrast = (page: Page, scope: string, fallback: string) =>
  page.evaluate(({ scope, fallback }) => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    const rgba = (color: string) => {
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = color;
      canvas.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data;
      return [r, g, b, a / 255];
    };
    const over = (top: number[], under: number[]) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1);
    const luminance = (color: number[]) => {
      const [r, g, b] = color.slice(0, 3).map((c) => (c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const background = (element: Element | null): number[] => {
      if (!element) return [255, 255, 255, 1];
      const style = getComputedStyle(element);
      if (style.backgroundImage.includes('gradient')) return rgba(fallback);
      const own = rgba(style.backgroundColor);
      return own[3] === 1 ? own : over(own, background(element.parentElement));
    };
    const failures: string[] = [];
    let checked = 0;
    for (const element of document.querySelectorAll(`${scope} *`)) {
      const text = [...element.childNodes].filter((node) => node.nodeType === 3).map((node) => node.textContent!.trim()).join('');
      if (!text || !element.checkVisibility() || element.closest('.sr-only,noscript')) continue;
      const style = getComputedStyle(element);
      const under = background(element);
      const [a, b] = [luminance(over(rgba(style.color), under)), luminance(under)].sort((x, y) => y - x);
      const size = parseFloat(style.fontSize);
      const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
      const ratio = (a + 0.05) / (b + 0.05);
      checked++;
      if (ratio < (large ? 3 : 4.5)) failures.push(`${ratio.toFixed(2)} "${text.slice(0, 40)}"`);
    }
    if (!checked) failures.push(`nothing checked in ${scope}`);
    return failures;
  }, { scope, fallback });

for (const path of ['/', '/demo']) {
  for (const colorScheme of ['light', 'dark'] as const) {
    test(`${path} is readable and fits every width (${colorScheme})`, async ({ page }, info) => {
      await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
      await page.goto(path);
      if (path === '/demo') await expect(page.getByRole('button', { name: /^Hand to an agent/ })).toHaveCount(3);
      // The hero's gradients never get lighter than the preview card's top stop.
      expect(await lowContrast(page, 'main', '#172130')).toEqual([]);
      expect(await lowContrast(page, '.mkt-header', '#172130')).toEqual([]);

      const levels = await page.getByRole('heading').evaluateAll((all) => all.map((heading) => Number(heading.tagName[1])));
      expect(levels.filter((level) => level === 1)).toHaveLength(1);
      levels.forEach((level, index) => expect(level - (levels[index - 1] ?? 0), `heading ${index}`).toBeLessThanOrEqual(1));
      expect(await page.locator('main img:not([alt])').count()).toBe(0);
      const ids = await page.locator('[id]').evaluateAll((all) => all.map((element) => element.id));
      expect(new Set(ids).size).toBe(ids.length);

      for (const width of [320, 390, 768, 900, 1024, 1280]) {
        await page.setViewportSize({ width, height: 900 });
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
        expect(overflow, `overflow at ${width}px`).toBeLessThanOrEqual(0);
        if (width === 390 || width === 1280)
          await page.screenshot({ path: info.outputPath(`${path === '/' ? 'home' : 'demo'}-${colorScheme}-${width}.png`), fullPage: path === '/demo' });
      }
    });
  }
}

test('the demo works by keyboard and copies the prompt', async ({ page, browserName }) => {
  // Only Chromium lets a test read the clipboard, so record what the page asks to copy.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: async (text: string) => { (window as any).copied = text; } } });
  });
  await page.goto('/demo');
  const choices = page.getByRole('button', { name: /^Hand to an agent/ });
  await expect(choices).toHaveCount(3);
  await page.getByLabel('Attention period').focus();
  // Safari on macOS tabs only to form fields unless Option is held.
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab';
  await page.keyboard.press(tab);
  await expect(page.getByLabel('Sort attention items')).toBeFocused();
  await page.keyboard.press(tab);
  await expect(choices.nth(0)).toBeFocused();
  await page.keyboard.press(tab);
  await expect(choices.nth(1)).toBeFocused();
  expect(await choices.nth(1).evaluate((button) => getComputedStyle(button).outlineStyle)).not.toBe('none');
  expect((await choices.nth(1).boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await page.keyboard.press('Enter');
  await expect(choices.nth(1)).toHaveAttribute('aria-pressed', 'true');
  const handoff = page.getByRole('region', { name: 'Agent handoff' });
  await expect(handoff.getByRole('status')).toContainText('Mobile conversion rate fell -67%');
  await handoff.getByRole('button', { name: 'Copy agent prompt' }).click();
  await expect(handoff.getByText('agent prompt copied')).toBeAttached();
  expect(await page.evaluate(() => (window as any).copied)).toBe(await handoff.locator('pre').innerText());

  await page.getByLabel('Sort attention items').selectOption('opportunity');
  await expect(choices.nth(1)).toHaveAccessibleName(/New referral/);
  await expect(handoff.getByRole('status')).toContainText('Mobile conversion rate');
});

test('the homepage ships no framework JavaScript and does not shift', async ({ page, browserName }, info) => {
  const scripts: string[] = [];
  page.on('request', (request) => { if (request.resourceType() === 'script') scripts.push(new URL(request.url()).pathname); });
  await page.addInitScript(() => {
    (window as any).vitals = { cls: 0, lcp: 0 };
    const watch = (type: string, handle: (entry: any) => void) => {
      if (PerformanceObserver.supportedEntryTypes.includes(type))
        new PerformanceObserver((list) => list.getEntries().forEach(handle)).observe({ type, buffered: true });
    };
    watch('layout-shift', (entry) => { if (!entry.hadRecentInput) (window as any).vitals.cls += entry.value; });
    watch('largest-contentful-paint', (entry) => { (window as any).vitals.lcp = entry.startTime; });
  });
  const response = await page.goto('/', { waitUntil: 'load' });
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve, 200))));
  expect(scripts).toEqual(['/5186630f9a8b.js']);
  const html = (await response!.body()).length;
  const vitals = await page.evaluate(() => (window as any).vitals);
  info.annotations.push({ type: 'measured', description: JSON.stringify({ browserName, htmlBytes: html, ...vitals }) });
  console.log(`home (${browserName}): ${html} B HTML, CLS ${vitals.cls.toFixed(4)}, LCP ${Math.round(vitals.lcp)} ms (local)`);
  expect(html).toBeLessThan(200_000);
  if (browserName === 'chromium') {
    expect(vitals.lcp).toBeGreaterThan(0);
    expect(vitals.cls).toBeLessThan(0.1);
  }
});

tracked('measures named calls to action from the homepage through the demo', async ({ page, site: { origin, sent } }) => {
  await page.goto(origin);
  await expect.poll(() => sent.map((event) => event.name)).toEqual(['pageview']);
  await page.locator('main').getByRole('link', { name: 'Try the demo' }).click();
  await page.waitForURL('**/demo');
  await expect.poll(() => clicks(sent)).toEqual([{ cta: 'home_hero_demo', element: 'a' }]);
  await expect.poll(() => sent.filter((event) => event.name === 'pageview').map((event) => new URL(event.url).pathname)).toEqual(['/', '/demo']);
  await page.getByRole('button', { name: /^Hand to an agent.*New referral/ }).click();
  await page.locator('main').getByRole('link', { name: 'Start free in the cloud' }).click();
  await page.waitForURL('**/register');
  // Delivery order inside a batch is not guaranteed.
  await expect.poll(() => clicks(sent).map((click) => click.cta).sort(), { timeout: 10_000 })
    .toEqual(['demo_handoff_newReferral', 'demo_start', 'home_hero_demo']);
  expect(await page.context().cookies()).toEqual([]);
});

tracked('Global Privacy Control removes the call-to-action name', async ({ page, site: { origin, sent } }) => {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', { get: () => true }));
  await page.goto(`${origin}/demo`);
  await expect.poll(() => sent.length).toBe(1);
  await page.getByRole('button', { name: /^Hand to an agent.*New referral/ }).click();
  await expect.poll(() => clicks(sent), { timeout: 10_000 }).toEqual([{}]);
});

tracked('Do Not Track sends nothing', async ({ page, site: { origin, sent } }) => {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'doNotTrack', { get: () => '1' }));
  const tracker = page.waitForResponse('**/5186630f9a8b.js');
  await page.goto(origin);
  await tracker;
  await page.locator('main').getByRole('link', { name: 'Try the demo' }).click();
  await page.waitForURL('**/demo');
  await expect(page.getByRole('button', { name: /^Hand to an agent/ })).toHaveCount(3);
  // Longer than the tracker's five-second batch interval.
  await page.waitForTimeout(5_500);
  expect(sent).toEqual([]);
});
