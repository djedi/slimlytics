// @vitest-environment node
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { build } from 'vite';
import { beforeAll, describe, expect, it } from 'vitest';
import { PRIVATE_PREFIXES } from '../src/nextjs';
// @ts-ignore -- jsdom ships no type declarations; it is only used here to load whole pages.
import { JSDOM, VirtualConsole } from 'jsdom';

const root = join(__dirname, '..');
const wordpress = join(root, 'wordpress');
const plugin = join(wordpress, 'slimlytics');
const example = join(root, 'examples', 'wordpress');
const read = (...path: string[]) => readFileSync(join(...path), 'utf8');
const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  const path = join(dir, entry.name);
  if (entry.isDirectory()) return entry.name === 'assets' ? [] : files(path);
  return entry.isFile() && entry.name !== '.env' && entry.name !== 'slimlytics.zip' ? [path] : [];
});

type Settings = Record<string, string>;
const defaults: Settings = {
  'write-key': '', endpoint: '/api/collect', 'append-write-key': 'true', 'require-consent': 'false', disabled: 'false', 'gpc-mode': ''
};
const head = (settings: Settings) => Object.entries({ ...defaults, ...settings })
  .map(([name, value]) => `<meta name="slimlytics-${name}" content="${value}">`).join('');

let bundle: string;
beforeAll(async () => {
  const result = await build({ configFile: join(root, 'vite.wordpress.config.ts'), root, logLevel: 'silent', build: { write: false } });
  const [{ output }] = result as unknown as Array<{ output: Array<{ code: string }> }>;
  expect(output).toHaveLength(1);
  bundle = output[0].code;
}, 30_000);

interface Page { window: any; requests: Array<{ url: string; body: any }>; next(path: string): Page }

/** One full page load, as WordPress serves it: new document, same origin storage. */
function load(path: string, settings: Settings, body = '', storage: Record<string, string> = {}): Page {
  const requests: Page['requests'] = [];
  const virtualConsole = new VirtualConsole();
  virtualConsole.on('jsdomError', (error: Error) => { throw error; });
  const { window } = new JSDOM(`<!doctype html><html><head>${head(settings)}</head><body>${body}</body></html>`, {
    url: `https://blog.test${path}`, runScripts: 'outside-only', virtualConsole
  });
  for (const [key, value] of Object.entries(storage)) window.localStorage.setItem(key, value);
  window.fetch = async (url: string, init: { body: string }) => {
    requests.push({ url, body: JSON.parse(init.body) });
    return { ok: true, status: 202 };
  };
  window.eval(bundle);
  window.eval(read(example, 'slimlytics-demo', 'site.js'));
  return { window, requests, next: (to) => load(to, settings, body, { ...window.localStorage }) };
}
const hide = (page: Page) => {
  Object.defineProperty(page.window.document, 'visibilityState', { value: 'hidden', configurable: true });
  page.window.document.dispatchEvent(new page.window.Event('visibilitychange'));
};
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const names = (page: Page) => page.requests.map((r) => r.body.name);

const demo = read(example, 'slimlytics-demo', 'slimlytics-demo.php');
const banner = demo.match(/<aside[\s\S]*<\/aside>/)![0];
const button = demo.match(/<button[^>]*data-analytics-event[\s\S]*?<\/button>/)![0];

describe('WordPress script on whole pages', () => {
  it('is one self-contained classic script', () => {
    expect(bundle).not.toMatch(/^\s*(?:import|export)\b/m);
  });

  it('counts each full page load once and sends the optional event', async () => {
    const key = randomUUID();
    const home = load('/', { 'write-key': key }, button);
    await settle();
    expect(home.requests.map((r) => r.url)).toEqual([`/api/collect/${key}`]);
    const pricing = home.next('/pricing/');
    await new Promise((resolve) => pricing.window.document.addEventListener('DOMContentLoaded', resolve, { once: true }));
    pricing.window.document.querySelector('[data-analytics-event]').click();
    await settle();
    hide(pricing);
    await settle();
    expect(names(pricing)).toEqual(['pageview', 'signup_click']);
    expect(pricing.requests[1].body.properties).toEqual({ plan: 'pro' });
  });

  it('never sends search terms or key-bearing URLs', async () => {
    const term = `term${randomUUID().slice(0, 8)}`;
    const search = load(`/?s=${term}`, { 'write-key': randomUUID() });
    const lost = load('/my-account/lost-password/', { 'write-key': randomUUID() });
    await settle();
    expect(search.requests).toHaveLength(1);
    expect(JSON.stringify(search.requests)).not.toContain(term);
    expect(lost.requests).toHaveLength(0);
  });

  it('remembers consent across page loads and stops after withdrawal', async () => {
    const first = load('/', { 'write-key': randomUUID(), 'require-consent': 'true' }, banner);
    const click = (page: Page, choice: string) =>
      page.window.document.querySelector(`[data-analytics-consent="${choice}"]`).click();
    await settle();
    expect(first.requests).toHaveLength(0);
    expect(first.window.document.getElementById('analytics-consent').hidden).toBe(false);
    click(first, 'granted');
    hide(first);
    await settle();
    expect(names(first)).toEqual(['pageview']);
    const second = first.next('/pricing/');
    await settle();
    hide(second);
    await settle();
    expect(names(second)).toEqual(['pageview']);
    click(second, 'denied');
    const third = second.next('/');
    hide(third);
    await settle();
    expect(third.requests).toHaveLength(0);
  });

  it('honors withdrawal in other tabs and on history restoration', async () => {
    for (const type of ['storage', 'pageshow']) {
      const { window } = load('/', { 'write-key': randomUUID(), 'require-consent': 'true' }, banner,
        { 'analytics-consent': 'granted' });
      await settle();
      expect(window.slimlytics.diagnostics().consent).toBe('granted');
      window.localStorage.setItem('analytics-consent', 'denied');
      window.dispatchEvent(type === 'storage'
        ? new window.StorageEvent(type, { key: 'analytics-consent' })
        : new window.PageTransitionEvent(type, { persisted: true }));
      expect(window.slimlytics.diagnostics().consent).toBe('denied');
      window.close();
    }
  });

  it.each(['', 'denied'])('hands demo choice "%s" to a late provider', async (saved) => {
    const page = load('/', { 'write-key': randomUUID(), 'require-consent': 'true' }, banner,
      saved ? { 'analytics-consent': saved } : {});
    const { window } = page;
    await settle();
    expect(page.requests).toHaveLength(0);
    window.wp_consent_type = 'optin';
    window.wp_has_consent = () => true;
    window.dispatchEvent(new window.Event('wp_consent_type_defined'));
    expect(window.slimlytics.diagnostics()).toMatchObject({ consent: 'granted', pageViews: 1 });
    expect(window.document.getElementById('analytics-consent').hidden).toBe(true);
    window.slimlytics.consent('denied');
    window.dispatchEvent(new window.Event('wp_consent_type_defined'));
    expect(window.slimlytics.diagnostics().consent).toBe('denied');
    window.close();
  });

  it('hides the demo banner when a provider initializes on window', async () => {
    const { window } = load('/', { 'write-key': randomUUID(), 'require-consent': 'true' }, banner);
    await settle();
    const panel = window.document.getElementById('analytics-consent');
    expect(panel.hidden).toBe(false);
    window.wp_consent_type = 'optin';
    window.wp_has_consent = () => false;
    window.dispatchEvent(new window.Event('wp_consent_type_defined'));
    expect(panel.hidden).toBe(true);
    expect(window.slimlytics.diagnostics().consent).toBe('denied');
    window.close();
  });

  it('never lets a saved demo choice override a later WP provider', async () => {
    const { window } = load('/', { 'write-key': randomUUID(), 'require-consent': 'true' }, banner);
    window.localStorage.setItem('analytics-consent', 'granted');
    window.dispatchEvent(new window.StorageEvent('storage', { key: 'analytics-consent' }));
    expect(window.slimlytics.diagnostics().consent).toBe('denied');
    window.wp_consent_type = 'optin';
    window.wp_has_consent = () => false;
    await settle();
    window.localStorage.setItem('analytics-consent', 'granted');
    window.dispatchEvent(new window.StorageEvent('storage', { key: 'analytics-consent' }));
    expect(window.slimlytics.diagnostics().consent).toBe('denied');
    expect(window.document.getElementById('analytics-consent').hidden).toBe(true);
    window.close();
  });

  it('sends nothing when disabled', async () => {
    const page = load('/', { 'write-key': randomUUID(), disabled: 'true' });
    await settle();
    expect(page.window.slimlytics.status()).toMatch(/disabled by configuration/);
    expect(page.requests).toHaveLength(0);
  });
});

describe('WordPress plugin contract', () => {
  it('refuses the same private credential prefixes in PHP and in the browser', () => {
    const list = read(plugin, 'includes', 'config.php').match(/PRIVATE_PREFIXES = array\(([^)]*)\)/)![1];
    expect([...list.matchAll(/'([^']+)'/g)].map((m) => m[1])).toEqual(PRIVATE_PREFIXES);
  });

  it('renders exactly the settings the script reads', () => {
    const php = read(plugin, 'includes', 'frontend.php');
    const names = [...php.matchAll(/'([a-z-]+)'\s*=>\s*\$config/g)].map((m) => m[1]);
    expect(names.sort()).toEqual(Object.keys(defaults).sort());
  });

  it('warns about the same slugs the tracker refuses to send', () => {
    const words = read(root, 'src', 'index.ts').match(/\/(reset\|[a-z|]+)\/i\.test\(part\)/)![1];
    const php = read(plugin, 'includes', 'diagnostics.php');
    expect(php).toContain(`'${words}'`);
    expect(php).toContain('> 32');
  });

  it('cannot be replaced by a same-named directory plugin and is part of the build', () => {
    expect(read(plugin, 'slimlytics.php')).toMatch(/Update URI:\s+false/);
    expect(JSON.parse(read(root, 'package.json')).scripts.build).toContain('vite.wordpress.config.ts');
  });

  it('blocks direct access to every PHP file', () => {
    for (const path of files(plugin).filter((p) => p.endsWith('.php'))) {
      expect(readFileSync(path, 'utf8'), path).toMatch(/defined\( '(?:ABSPATH|WP_UNINSTALL_PLUGIN)' \) \|\| exit;/);
    }
  });

  it('contains no hardcoded keys, tokens or passwords', () => {
    for (const path of [...files(wordpress), ...files(example)]) {
      const text = readFileSync(path, 'utf8');
      expect(text, path).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-/i);
      expect(text, path).not.toMatch(/(?:slyt|slrt)_\w/);
      // MARIADB_RANDOM_ROOT_PASSWORD is a flag: the image generates the password itself.
      expect(text, path).not.toMatch(/(?<!RANDOM_ROOT_)PASSWORD\s*[:=]\s*["']?[a-z0-9]/i);
    }
  });
});
