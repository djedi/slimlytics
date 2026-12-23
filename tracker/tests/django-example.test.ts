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
const app = join(root, 'django', 'slimlytics_django');
const example = join(root, 'examples', 'django');
const read = (...path: string[]) => readFileSync(join(...path), 'utf8');
const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  if (entry.isSymbolicLink() || ['__pycache__', '.venv', 'build'].includes(entry.name)) return [];
  const path = join(dir, entry.name);
  return entry.isDirectory() ? files(path) : entry.isFile() && /\.(py|html|js|md|toml)$/.test(path) ? [path] : [];
});
const escapeHtml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
  .replace(/"/g, '&quot;').replace(/'/g, '&#x27;');

type Context = Record<string, string | boolean>;
const defaults: Context = {
  write_key: '', endpoint: '/api/collect', append_write_key: true, require_consent: false, disabled: false, gpc_mode: '', nonce: ''
};

/** Minimal emulation of the Django template language used by the tag (tests/ has the real thing). */
function renderTag(context: Context): string {
  const c = { ...defaults, ...context };
  const html = read(app, 'templates', 'slimlytics_django', 'tag.html')
    .replace(/\{#.*?#\}/g, '')
    .replace(/\{% load static %\}/g, '')
    .replace(/\{% static '([^']+)' %\}/g, '/static/$1')
    .replace(/\{% if (\w+) %\}([\s\S]*?)\{% endif %\}/g, (_m, k, body) => (c[k] ? body : ''))
    .replace(/\{\{ (\w+)\|yesno:'true,false' \}\}/g, (_m, k) => (c[k] ? 'true' : 'false'))
    .replace(/\{\{ (\w+)(?:\|force_escape)? \}\}/g, (_m, k) => escapeHtml(String(c[k])));
  expect(html).not.toMatch(/\{[{%#]/);
  return html;
}

let bundle: string;
beforeAll(async () => {
  const result = await build({ configFile: join(root, 'vite.django.config.ts'), root, logLevel: 'silent', build: { write: false } });
  const [{ output }] = result as unknown as Array<{ output: Array<{ code: string }> }>;
  expect(output).toHaveLength(1);
  bundle = output[0].code;
}, 30_000);

interface Page { window: any; requests: Array<{ url: string; body: any }>; logs: string[]; next(path: string): Page }

/** One full page load, as Django serves it: new document, same origin storage. */
function load(path: string, context: Context, body = '', storage: Record<string, string> = {}): Page {
  const requests: Page['requests'] = [];
  const logs: string[] = [];
  const virtualConsole = new VirtualConsole();
  virtualConsole.on('warn', (message: string) => logs.push(message));
  virtualConsole.on('jsdomError', (error: Error) => { throw error; });
  const { window } = new JSDOM(`<!doctype html><html><head>${renderTag(context)}</head><body>${body}</body></html>`, {
    url: `https://shop.test${path}`, runScripts: 'outside-only', virtualConsole
  });
  for (const [key, value] of Object.entries(storage)) window.localStorage.setItem(key, value);
  window.fetch = async (url: string, init: { body: string }) => {
    requests.push({ url, body: JSON.parse(init.body) });
    return { ok: true, status: 202 };
  };
  window.eval(bundle);
  window.eval(read(example, 'demo', 'static', 'demo', 'site.js'));
  return { window, requests, logs, next: (to) => load(to, context, body, { ...window.localStorage }) };
}
const hide = (page: Page) => {
  Object.defineProperty(page.window.document, 'visibilityState', { value: 'hidden', configurable: true });
  page.window.document.dispatchEvent(new page.window.Event('visibilitychange'));
};
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const names = (page: Page) => page.requests.map((r) => r.body.name);

const banner = read(example, 'demo', 'templates', 'base.html').match(/<aside[\s\S]*<\/aside>/)![0];
const pricingButton = read(example, 'demo', 'templates', 'pricing.html').match(/<button[\s\S]*?<\/button>/)![0];

describe('Django static script on whole pages', () => {
  it('is one self-contained classic script, so it works without a bundler or CORS on STATIC_URL', () => {
    expect(bundle).not.toMatch(/^\s*(?:import|export)\b/m);
    expect(renderTag({})).toMatch(/<script defer src="\/static\/slimlytics_django\/slimlytics\.js"><\/script>/);
  });

  it('counts each full page load once and sends the optional event', async () => {
    const key = randomUUID();
    const home = load('/', { write_key: key }, pricingButton);
    await settle();
    expect(home.requests).toHaveLength(1);
    expect(home.requests[0].url).toBe(`/api/collect/${key}`);
    const pricing = home.next('/pricing/');
    pricing.window.document.querySelector('[data-analytics-event]').click();
    await settle();
    hide(pricing);
    await settle();
    expect(names(pricing)).toEqual(['pageview', 'signup_click']);
    expect(pricing.requests[1].body.properties).toEqual({ plan: 'pro' });
  });

  it('remembers consent across page loads and stops after withdrawal', async () => {
    const first = load('/', { write_key: randomUUID(), require_consent: true }, banner);
    const visible = (page: Page) => !page.window.document.getElementById('analytics-consent').hidden;
    const click = (page: Page, choice: string) =>
      page.window.document.querySelector(`[data-analytics-consent="${choice}"]`).click();
    await settle();
    expect(first.requests).toHaveLength(0);
    expect(visible(first)).toBe(true);
    click(first, 'granted');
    hide(first);
    await settle();
    expect(names(first)).toEqual(['pageview']);

    const second = first.next('/pricing/');
    hide(second);
    await settle();
    expect(names(second)).toEqual(['pageview']);
    expect(second.window.document.getElementById('analytics-consent-form').hidden).toBe(true);

    click(second, 'denied');
    const third = second.next('/');
    hide(third);
    await settle();
    expect(third.requests).toHaveLength(0);
  });

  it('honors withdrawal in other tabs and on history restoration', () => {
    for (const type of ['storage', 'pageshow']) {
      const { window } = load('/', { write_key: randomUUID(), require_consent: true }, banner,
        { 'analytics-consent': 'granted' });
      expect(window.slimlytics.diagnostics().consent).toBe('granted');
      window.localStorage.setItem('analytics-consent', 'denied');
      window.dispatchEvent(type === 'storage'
        ? new window.StorageEvent(type, { key: 'analytics-consent' })
        : new window.PageTransitionEvent(type, { persisted: true }));
      expect(window.slimlytics.diagnostics().consent).toBe('denied');
      window.close();
    }
  });

  it('hides the banner when consent is not required', () => {
    const page = load('/', { write_key: randomUUID() }, banner);
    expect(page.window.document.getElementById('analytics-consent').hidden).toBe(true);
  });

  it('sends nothing when disabled and escapes hostile values', async () => {
    const page = load('/', { write_key: '"><img id=x>', disabled: true });
    await settle();
    expect(page.window.document.getElementById('x')).toBeNull();
    expect(page.requests).toHaveLength(0);
    const disabled = load('/', { write_key: randomUUID(), disabled: true });
    await settle();
    expect(disabled.window.slimlytics.status()).toMatch(/disabled by configuration/);
    expect(disabled.requests).toHaveLength(0);
  });

  it('reports a missing key in the console', () => {
    expect(load('/', {}).logs.join(' ')).toContain("SLIMLYTICS['WRITE_KEY']");
  });
});

describe('Django package contract', () => {
  it('refuses the same private credential prefixes in Python and in the browser', () => {
    const tuple = read(app, 'conf.py').match(/PRIVATE_PREFIXES = \(([^)]*)\)/)![1];
    expect([...tuple.matchAll(/"([^"]+)"/g)].map((m) => m[1])).toEqual(PRIVATE_PREFIXES);
  });

  it('ships the template and static script as package data', () => {
    const project = read(root, 'django', 'pyproject.toml');
    expect(project).toContain('templates/slimlytics_django/*.html');
    expect(project).toContain('static/slimlytics_django/*.js');
    expect(JSON.parse(read(root, 'package.json')).scripts.build).toContain('vite.django.config.ts');
  });

  it('contains no hardcoded keys or tokens', () => {
    const generated = join(app, 'static');
    for (const path of [...files(join(root, 'django')), ...files(example)].filter((p) => !p.startsWith(generated))) {
      const text = readFileSync(path, 'utf8');
      expect(text, path).not.toMatch(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-/i);
      expect(text, path).not.toMatch(/(?:slyt|slrt)_\w|SECRET_KEY\s*=\s*["']/);
    }
  });
});
