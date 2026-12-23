// @vitest-environment node
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import type { AddressInfo } from 'node:net';
import { build } from 'vite';
import { beforeAll, describe, expect, it } from 'vitest';
import { PRIVATE_PREFIXES } from '../src/nextjs';
// @ts-ignore -- jsdom ships no type declarations; it is only used here to load whole pages.
import { JSDOM, VirtualConsole } from 'jsdom';
// @ts-ignore -- plain JavaScript example.
import { createPreview, renderPage } from '../examples/shopify/preview.mjs';
// @ts-ignore -- plain JavaScript example.
import { render } from '../examples/shopify/liquid.mjs';

const root = join(__dirname, '..');
const app = join(root, 'shopify');
const example = join(root, 'examples', 'shopify');
const read = (...path: string[]) => readFileSync(join(...path), 'utf8');
const block = read(app, 'extensions', 'slimlytics', 'blocks', 'slimlytics.liquid');
const schema = JSON.parse(block.match(/{% schema %}([\s\S]*){% endschema %}/)![1]);
const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  const path = join(dir, entry.name);
  // Built output, dependencies and local Shopify CLI state are not source.
  if (entry.isDirectory()) return ['extensions/slimlytics/assets', 'node_modules', '.shopify'].some((p) => path.endsWith(p)) ? [] : files(path);
  return [path];
});

let bundle: string;
beforeAll(async () => {
  const result = await build({ configFile: join(root, 'vite.shopify.config.ts'), root, logLevel: 'silent', build: { write: false } });
  const [{ output }] = result as unknown as Array<{ output: Array<{ code: string }> }>;
  expect(output).toHaveLength(1);
  bundle = output[0].code;
}, 30_000);

type Options = { settings?: Record<string, unknown>; designMode?: boolean; consentRegion?: boolean };
interface Page { window: any; requests: Array<{ url: string; body: any }>; next(path: string): Page }

/** One full page load of the example theme, with the real app embed markup and built script. */
function load(path: string, options: Options = {}, storage: Record<string, string> = {}): Page {
  const settings = { write_key: randomUUID(), endpoint: 'https://analytics.example/api/collect', ...options.settings };
  const requests: Page['requests'] = [];
  const virtualConsole = new VirtualConsole();
  virtualConsole.on('jsdomError', (error: Error) => { throw error; });
  const { window } = new JSDOM(renderPage(path, { ...options, settings }), {
    url: `https://shop.test${path}`, runScripts: 'outside-only', virtualConsole
  });
  for (const [key, value] of Object.entries(storage)) window.localStorage.setItem(key, value);
  window.fetch = async (url: string, init: { body: string }) => {
    requests.push({ url, body: JSON.parse(init.body) });
    return { ok: true, status: 202 };
  };
  window.eval(read(example, 'customer-privacy.js'));
  window.eval(bundle);
  window.eval(read(example, 'theme', 'assets', 'slimlytics-demo.js'));
  return { window, requests, next: (to) => load(to, { ...options, settings }, { ...window.localStorage }) };
}
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const ready = async (page: Page) => {
  if (page.window.document.readyState === 'loading') {
    await new Promise((resolve) => page.window.document.addEventListener('DOMContentLoaded', resolve, { once: true }));
  }
  await settle();
};
const hide = async (page: Page) => {
  Object.defineProperty(page.window.document, 'visibilityState', { value: 'hidden', configurable: true });
  page.window.document.dispatchEvent(new page.window.Event('visibilitychange'));
  await settle();
};
const names = (page: Page) => page.requests.map((r) => r.body.name);
const answer = (page: Page, choice: string) =>
  page.window.document.querySelector(`[data-analytics-consent="${choice}"]`).click();

describe('Shopify app embed on whole pages', () => {
  it('is one self-contained classic script', () => {
    expect(bundle).not.toMatch(/^\s*(?:import|export)\b/m);
  });

  it('counts each full page load once and sends the optional event', async () => {
    const write_key = randomUUID();
    const home = load('/', { settings: { write_key } });
    await ready(home);
    expect(home.requests.map((r) => r.url)).toEqual([`https://analytics.example/api/collect/${write_key}`]);
    const product = home.next('/products/demo-mug?variant=1');
    await ready(product);
    const form = product.window.document.querySelector('form[action="/cart/add"]');
    form.dispatchEvent(new product.window.Event('submit', { bubbles: true, cancelable: true }));
    await hide(product);
    expect(names(product)).toEqual(['pageview', 'add_to_cart']);
    expect(product.requests[0].body.url).toBe('https://shop.test/products/demo-mug');
    expect(product.requests[1].body.properties).toEqual({ product: 'demo-mug' });
  }, 15_000);

  it('never sends search terms', async () => {
    const term = `term${randomUUID().slice(0, 8)}`;
    const search = load(`/search?q=${term}`);
    await ready(search);
    expect(search.requests).toHaveLength(1);
    expect(JSON.stringify(search.requests)).not.toContain(term);
  });

  it('waits for the consent panel, remembers the answer and stops after withdrawal', async () => {
    const first = load('/', { consentRegion: true });
    await ready(first);
    const panel = first.window.document.getElementById('analytics-consent-form');
    expect(first.requests).toHaveLength(0);
    expect(panel.hidden).toBe(false);
    answer(first, 'granted');
    await settle();
    expect(names(first)).toEqual(['pageview']);
    expect(panel.hidden).toBe(true);
    const second = first.next('/products/demo-mug');
    await ready(second);
    expect(names(second)).toEqual(['pageview']);
    answer(second, 'denied');
    const third = second.next('/');
    await ready(third);
    await hide(third);
    expect(third.requests).toHaveLength(0);
  });

  it('asks everywhere when explicit consent is required', async () => {
    const page = load('/', { settings: { require_consent: true } });
    await ready(page);
    expect(page.requests).toHaveLength(0);
    answer(page, 'granted');
    await settle();
    expect(names(page)).toEqual(['pageview']);
  });

  it('sends nothing when disabled or inside the theme editor', async () => {
    for (const options of [{ settings: { disabled: true } }, { designMode: true }]) {
      const page = load('/', options);
      await ready(page);
      expect(page.window.slimlytics.status()).toMatch(/disabled by configuration/);
      expect(page.requests).toHaveLength(0);
    }
  });
});

describe('Shopify app embed markup', () => {
  const markup = (settings: Record<string, unknown>) => renderPage('/', { settings });

  it('never renders a private credential into the page', () => {
    for (const prefix of [...PRIVATE_PREFIXES, 'shpat_', 'shpss_']) {
      const token = prefix + randomUUID().slice(prefix.length);
      expect(markup({ write_key: token })).not.toContain(token);
      expect(markup({ endpoint: `https://analytics.example/${token}` })).not.toContain(token);
    }
    for (const prefix of PRIVATE_PREFIXES) {
      const token = prefix + randomUUID();
      const html = markup({ write_key: token, endpoint: 'https://analytics.example/api/collect' });
      expect(html).not.toContain(token);
      expect(html).toContain('name="slimlytics-write-key" content="invalid"');
    }
    const secret = randomUUID();
    for (const endpoint of [`https://user:${secret}@analytics.example/`, `https://analytics.example/?token=${secret}`]) {
      expect(markup({ write_key: randomUUID(), endpoint })).not.toContain(secret);
    }
  });

  it('escapes settings', () => {
    expect(markup({ write_key: '', endpoint: '"><script>alert(1)</script>' })).not.toContain('<script>alert(1)');
  });

  it('is a head app embed whose settings are exactly the ones it reads', () => {
    expect(schema.target).toBe('head');
    expect(schema.name.length).toBeLessThanOrEqual(25);
    const used = [...block.matchAll(/block\.settings\.(\w+)/g)].map((m) => m[1]);
    expect([...new Set(used)].sort()).toEqual(schema.settings.flatMap((s: { id?: string }) => s.id ?? []).sort());
    expect(schema.settings.find((s: { id?: string }) => s.id === 'write_key').default).toBeUndefined();
  });

  it('ships in the build and contains no hardcoded keys or tokens', () => {
    expect(read(app, 'shopify.app.toml')).toMatch(/\[access_scopes\]\s+scopes = ""/);
    expect(JSON.parse(read(root, 'package.json')).scripts.build).toContain('vite.shopify.config.ts');
    for (const path of [...files(app), ...files(example)]) {
      const text = readFileSync(path, 'utf8');
      expect(text, path).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-/i);
      expect(text, path).not.toMatch(/(?:slyt|slrt|shpat|shpss)_\w/);
    }
  });
});

describe('Shopify offline preview', () => {
  it('rejects Liquid it does not support instead of rendering it wrongly', () => {
    expect(() => render('{% render "x" %}', {})).toThrow(/unsupported/i);
    expect(() => render('{{ a | money }}', {})).toThrow(/unsupported/i);
    expect(() => render('{% if a %}', {})).toThrow(/unclosed/i);
  });

  it('serves the theme and logs what a collector would receive', async () => {
    const log: string[] = [];
    const server = createPreview({ script: bundle, log: (line: string) => log.push(line) });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    try {
      const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
      const html = await (await fetch(`${base}/`)).text();
      const script = html.match(/<script src="([^"]*slimlytics\.js)" defer>/)![1];
      expect(await (await fetch(base + script)).text()).toBe(bundle);
      const endpoint = html.match(/name="slimlytics-endpoint" content="([^"]+)"/)![1];
      const key = html.match(/name="slimlytics-write-key" content="([^"]+)"/)![1];
      const response = await fetch(`${endpoint}/${key}`, { method: 'POST', body: JSON.stringify({ name: 'pageview', url: `${base}/` }) });
      expect(response.status).toBe(202);
      expect(log).toEqual([`pageview ${base}/`]);
      expect((await fetch(`${endpoint}/${key}`, { method: 'POST', body: 'not json' })).status).toBe(400);
      expect((await fetch(`${base}/missing`)).status).toBe(404);
      const cart = await fetch(`${base}/cart/add`, { method: 'POST', redirect: 'manual' });
      expect(cart.headers.get('location')).toBe('/cart');
    } finally {
      server.close();
    }
  });
});
