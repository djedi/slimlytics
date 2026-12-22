import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  autoEventOptionsFromScript,
  createTracker,
  parseAutoEvents,
  sanitizeErrorMessage,
  toCollectInput,
  type Tracker,
  type TrackerEvent,
  type TrackerOptions
} from '../src/index';

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
// Random per run so no fixture value is fixed or guessable.
const secret = () => `${Math.random().toString(36).slice(2)}${Date.now().toString(36)}`;

let tracker: Tracker | undefined;
let sent: TrackerEvent[];

function start(options: Partial<TrackerOptions> = {}) {
  sent = [];
  const transport = vi.fn(async (_url: string, payload: { events: TrackerEvent[] }) => {
    sent.push(...payload.events);
    return true;
  });
  tracker = createTracker({ writeKey: 'wk', transport, batchInterval: 60_000, batchSize: 100, ...options });
  return transport;
}
const named = (name: string) => sent.filter((event) => event.type === 'event' && event.name === name);
const pages = () => sent.filter((event) => event.type === 'page');
async function drain() { await tick(); await tracker?.flush(); }

function element<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Record<string, string> = {}, text = '') {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  node.textContent = text;
  document.body.append(node);
  return node;
}
function click(node: Element) {
  node.addEventListener('click', (event) => event.preventDefault(), { once: true });
  (node as HTMLElement).click();
}
function setScroll(scrollY: number, viewport: number, height: number) {
  Object.defineProperty(window, 'scrollY', { value: scrollY, configurable: true });
  Object.defineProperty(window, 'innerHeight', { value: viewport, configurable: true });
  Object.defineProperty(document.documentElement, 'scrollHeight', { value: height, configurable: true });
  window.dispatchEvent(new Event('scroll'));
}

beforeEach(() => {
  Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
  Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
  history.replaceState({}, '', '/start');
  document.body.innerHTML = '';
  document.head.querySelectorAll('meta[name="slimlytics-status"]').forEach((meta) => meta.remove());
});
afterEach(() => {
  tracker?.destroy();
  tracker = undefined;
});

describe('granular opt-ins', () => {
  it('counts external files as outbound when downloads are off', async () => {
    start({ autoEvents: { outbound: true } });
    click(element('a', { href: 'https://outside.test/report.pdf' }));
    await drain();
    expect(named('outbound')).toHaveLength(1);
    expect(named('download')).toHaveLength(0);
  });

  it('resolves relative links and actions against the document base', async () => {
    start({ autoEvents: { outbound: true, forms: true } });
    const base = element('base', { href: 'https://outside.test/public/' });
    click(element('a', { href: 'info?private=yes' }));
    element('form', { action: 'send#private' }).dispatchEvent(new Event('submit'));
    base.remove();
    await drain();
    expect(named('outbound')[0]?.properties?.url).toBe('https://outside.test/public/info');
    expect(named('form_submit')[0]?.properties?.action).toBe('https://outside.test/public/send');
  });

  it('counts return visits after private and consent-denied routes only once', async () => {
    start();
    for (const route of ['/reset/abc', '/denied']) {
      tracker?.consent(route !== '/denied');
      history.pushState({}, '', route);
      await tick();
      tracker?.consent(true);
      history.pushState({}, '', '/start');
      history.replaceState({}, '', '/start');
      await drain();
    }
    expect(pages().map(page => page.url)).toEqual(Array(3).fill('https://site.test/start'));
  });

  it('keeps every interaction off by default', async () => {
    start();
    click(element('a', { href: 'https://outside.test/x' }));
    click(element('a', { href: '/files/report.pdf' }));
    click(element('button', { 'data-slimlytics-cta': 'signup' }));
    const form = element('form', { id: 'contact' });
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    setScroll(1000, 1000, 2000);
    window.dispatchEvent(new ErrorEvent('error', { message: 'boom' }));
    await drain();
    expect(named('outbound')).toHaveLength(0);
    expect(named('download')).toHaveLength(0);
    for (const name of ['cta_click', 'form_submit', 'scroll_depth', 'js_error', '404', 'video']) {
      expect(named(name)).toHaveLength(0);
    }
  });

  it('can enable link events individually', async () => {
    start({ autoEvents: { outbound: false, downloads: true } });
    click(element('a', { href: 'https://outside.test/x' }));
    click(element('a', { href: '/files/report.pdf' }));
    await drain();
    expect(named('outbound')).toHaveLength(0);
    expect(named('download')).toHaveLength(1);
  });

  it('enables explicit opt-ins even when automatic pageviews are off', async () => {
    start({ autoTrack: false, autoEvents: { cta: true } });
    click(element('a', { href: 'https://outside.test/x' }));
    click(element('button', { 'data-slimlytics-cta': 'pricing' }));
    await drain();
    expect(pages()).toHaveLength(0);
    expect(named('outbound')).toHaveLength(0);
    expect(named('cta_click')).toHaveLength(1);
  });

  it('parses script attributes into opt-ins', () => {
    expect(parseAutoEvents('forms, scroll,-outbound,unknown,errors')).toEqual({
      forms: true, scroll: true, outbound: false, errors: true
    });
    const script = document.createElement('script');
    script.dataset.autoEvents = 'notFound,video,cta';
    script.dataset.scrollThresholds = '10,50,abc,150,90';
    expect(autoEventOptionsFromScript(script)).toEqual({
      autoEvents: { notFound: true, video: true, cta: true },
      scrollThresholds: [10, 50, 90]
    });
    expect(autoEventOptionsFromScript(null)).toEqual({});
  });
});

describe('links and CTAs never collect DOM text or sensitive URLs', () => {
  it('strips query strings and fragments and sends no link text', async () => {
    const token = secret();
    start({ autoEvents: { outbound: true, downloads: true } });
    click(element('a', { href: `https://outside.test/path?token=${token}&ref=x#frag` }, `Private ${token}`));
    click(element('a', { href: `/files/report.pdf?signature=${token}` }, `Download ${token}`));
    await drain();
    expect(named('outbound')[0].properties).toEqual({ url: 'https://outside.test/path' });
    expect(named('download')[0].properties).toEqual({ url: `${location.origin}/files/report.pdf`, extension: 'pdf' });
    expect(JSON.stringify(sent)).not.toContain(token);
  });

  it('ignores mailto/tel links and opted-out elements', async () => {
    start({ autoEvents: { cta: true, outbound: true } });
    click(element('a', { href: 'mailto:someone@example.test' }));
    click(element('a', { href: 'https://outside.test/', 'data-slimlytics-ignore': '' }));
    click(element('button', { 'data-slimlytics-cta': 'x', 'data-slimlytics-ignore': '' }));
    await drain();
    expect(named('outbound')).toHaveLength(0);
    expect(named('cta_click')).toHaveLength(0);
  });

  it('labels CTA clicks only by the author-provided attribute', async () => {
    const text = secret();
    start({ autoEvents: { cta: true } });
    const button = element('button', { 'data-slimlytics-cta': 'start-trial' });
    const inner = document.createElement('span');
    inner.textContent = text;
    button.append(inner);
    click(inner);
    await drain();
    expect(named('cta_click')[0].properties).toEqual({ cta: 'start-trial', element: 'button' });
    expect(JSON.stringify(sent)).not.toContain(text);
  });
});

describe('form submissions', () => {
  it('honors submitter overrides and ignores opted-out submitters without reading values', async () => {
    start({ autoEvents: { forms: true } });
    const form = element('form', { method: 'get', action: '/preview' });
    const button = element('button', {
      formmethod: 'POST', formaction: 'https://outside.test/send?private=yes#secret',
      value: 'private', 'data-slimlytics-ignore': ''
    });
    form.append(button);
    const send = () => form.dispatchEvent(new SubmitEvent('submit', { submitter: button }));
    send();
    await drain();
    expect(named('form_submit')).toHaveLength(0);
    button.removeAttribute('data-slimlytics-ignore');
    send();
    await drain();
    expect(named('form_submit').map(e => e.properties)).toEqual([
      { method: 'post', action: 'https://outside.test/send' }
    ]);
  });

  it.each(['getAttribute', 'closest'])('handles a control shadowing %s without bypassing ignore', async (key) => {
    start({ autoEvents: { forms: true } });
    const form = element('form', { name: 'join', method: 'post', action: '/join?private=yes' });
    const input = document.createElement('input');
    input.name = key;
    input.value = secret();
    form.append(input);
    // JSDOM does not implement named control shadowing.
    Object.defineProperty(form, key, { value: input });
    form.setAttribute('data-slimlytics-ignore', '');
    form.dispatchEvent(new Event('submit'));
    await drain();
    expect(named('form_submit')).toHaveLength(0);
    form.removeAttribute('data-slimlytics-ignore');
    form.dispatchEvent(new Event('submit'));
    await drain();
    expect(named('form_submit').map(e => e.properties)).toEqual([
      { form: 'join', method: 'post', action: `${location.origin}/join` }
    ]);
  });

  it('records the form identifier but never field values', async () => {
    const value = secret();
    start({ autoEvents: { forms: true } });
    const form = element('form', { id: 'newsletter', method: 'post', action: `/subscribe?email=${value}` });
    form.innerHTML = `<input name="email" value="${value}"><textarea>${value}</textarea>`;
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await drain();
    expect(named('form_submit')).toHaveLength(1);
    expect(named('form_submit')[0].properties).toEqual({
      form: 'newsletter', method: 'post', action: `${location.origin}/subscribe`
    });
    expect(JSON.stringify(sent)).not.toContain(value);
  });

  it('does not double count a repeated submit of the same form', async () => {
    start({ autoEvents: { forms: true } });
    const form = element('form', { name: 'search' });
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await drain();
    expect(named('form_submit')).toHaveLength(1);
  });
});

describe('scroll thresholds', () => {
  it.each(['html', 'body'])('honors ignore on %s without consuming thresholds', async (tag) => {
    start({ autoEvents: { scroll: true }, scrollThresholds: [50] });
    const root = document.querySelector(tag)!;
    root.setAttribute('data-slimlytics-ignore', '');
    try {
      setScroll(400, 200, 1000);
      await drain();
      expect(named('scroll_depth')).toHaveLength(0);
    } finally {
      root.removeAttribute('data-slimlytics-ignore');
    }
    setScroll(400, 200, 1000);
    await drain();
    expect(named('scroll_depth')).toHaveLength(1);
  });

  it('reports each threshold once per page and resets after SPA navigation', async () => {
    start({ autoEvents: { scroll: true }, scrollThresholds: [50, 100] });
    setScroll(0, 500, 2000);
    setScroll(500, 500, 2000);
    setScroll(500, 500, 2000);
    setScroll(1500, 500, 2000);
    setScroll(0, 500, 2000);
    history.pushState({}, '', '/second');
    await tick();
    setScroll(1500, 500, 2000);
    await drain();
    expect(named('scroll_depth').map((event) => [event.url.endsWith('/second'), event.properties?.depth]))
      .toEqual([[false, 50], [false, 100], [true, 50], [true, 100]]);
  });
});

describe('SPA navigation', () => {
  it('records one pageview for repeated pushes, replaces and hash-only changes of the same URL', async () => {
    start();
    await tick();
    history.pushState({}, '', '/a');
    history.replaceState({}, '', '/a');
    history.pushState({}, '', '/a');
    history.pushState({}, '', '/a#section');
    await drain();
    expect(pages().map((event) => new URL(event.url).pathname)).toEqual(['/start', '/a']);
  });

  it('does not attach duplicate listeners across navigations', async () => {
    start({ autoEvents: { cta: true } });
    history.pushState({}, '', '/one');
    history.pushState({}, '', '/two');
    await tick();
    click(element('button', { 'data-slimlytics-cta': 'once' }));
    await drain();
    expect(named('cta_click')).toHaveLength(1);
  });
});

describe('sanitized JavaScript errors', () => {
  it('classifies rejected errors by name without trusting message text', async () => {
    start({ autoEvents: { errors: true } });
    const value = secret();
    for (const reason of [new TypeError(value), new RangeError(value), new Error(`SyntaxError: ${value}`)]) {
      window.dispatchEvent(Object.assign(new Event('unhandledrejection'), { reason }));
    }
    await drain();
    expect(named('js_error').map(e => e.properties?.message)).toEqual(['TypeError', 'RangeError', 'Error']);
    expect(JSON.stringify(sent)).not.toContain(value);
  });

  it.each(['html', 'body'])('respects %s opt-out without consuming errors or 404s', async (tag) => {
    const root = document.querySelector(tag)!;
    element('meta', { name: 'slimlytics-status', content: '404' });
    const fire = () => {
      window.dispatchEvent(new ErrorEvent('error', { message: 'TypeError' }));
      window.dispatchEvent(new Event('unhandledrejection'));
      tracker!.notFound();
    };
    root.setAttribute('data-slimlytics-ignore', '');
    try {
      start({ autoEvents: { errors: true, notFound: true } });
      fire();
      await drain();
      expect(sent.filter(e => e.type === 'event')).toEqual([]);
    } finally {
      root.removeAttribute('data-slimlytics-ignore');
    }
    fire();
    fire();
    await drain();
    expect(named('js_error').map(e => e.properties?.kind)).toEqual(['error', 'unhandledrejection']);
    expect(named('404')).toHaveLength(1);
  });

  it('removes URLs, emails and long tokens and caps the length', () => {
    const token = 'a'.repeat(20) + secret();
    const message = `Failed https://api.test/x?token=${token} for person@example.test ${token} ${'x'.repeat(500)}`;
    const clean = sanitizeErrorMessage(message);
    expect(clean).not.toContain(token);
    expect(clean).not.toContain('person@example.test');
    expect(clean).not.toContain('api.test/x?');
    expect(clean.length).toBeLessThanOrEqual(200);
    expect(clean).toBe('Error');
  });

  it('records errors and rejections deduplicated and capped per page', async () => {
    start({ autoEvents: { errors: true } });
    const fire = (message: string) => window.dispatchEvent(new ErrorEvent('error', {
      message, filename: `${location.origin}/app.js?v=${secret()}`, lineno: message.startsWith('Error ') ? Number(message.slice(6)) + 10 : 3, colno: 7
    }));
    fire('TypeError: x is undefined');
    fire('TypeError: x is undefined');
    for (let i = 0; i < 10; i += 1) fire(`Error ${i}`);
    const rejection = new Event('unhandledrejection') as Event & { reason?: unknown };
    rejection.reason = new Error('rejected');
    window.dispatchEvent(rejection);
    await drain();
    const errors = named('js_error');
    expect(errors).toHaveLength(5);
    expect(errors[0].properties).toEqual({
      message: 'TypeError', source: `${location.origin}/app.js`, line: 3, column: 7, kind: 'error'
    });
  });
});

describe('404 pages', () => {
  it('detects initial and rendered SPA markers without automatic pageviews', async () => {
    const meta = document.createElement('meta');
    meta.name = 'slimlytics-status';
    meta.content = '404';
    document.head.append(meta);
    start({ autoTrack: false, autoEvents: { notFound: true } });
    history.pushState({}, '', '/other');
    meta.content = '404';
    await drain();
    expect(pages()).toEqual([]);
    expect(named('404').map(e => e.properties?.path)).toEqual(['/start', '/other']);
  });

  it('waits for SPA status writes instead of inheriting the previous view', async () => {
    const meta = document.createElement('meta');
    meta.name = 'slimlytics-status';
    meta.content = '404';
    document.head.append(meta);
    start({ autoEvents: { notFound: true } });
    history.pushState({}, '', '/valid');
    await tick();
    document.title = 'Valid';
    await tick();
    meta.content = '200';
    await tick();
    history.pushState({}, '', '/missing');
    await tick();
    meta.content = '404';
    await tick();
    meta.content = '404';
    await drain();
    expect(named('404').map(e => e.properties?.path)).toEqual(['/start', '/missing']);
  });

  it('records a 404 event from the status meta tag once per URL, including after SPA navigation', async () => {
    const meta = document.createElement('meta');
    meta.name = 'slimlytics-status';
    meta.content = '404';
    document.head.append(meta);
    history.replaceState({}, '', '/missing?email=x');
    start({ autoEvents: { notFound: true } });
    history.replaceState({}, '', '/missing?email=x');
    await tick();
    meta.remove();
    history.pushState({}, '', '/fine');
    await tick();
    document.head.append(meta);
    history.pushState({}, '', '/gone');
    await drain();
    expect(named('404').map((event) => event.properties)).toEqual([{ path: '/missing' }, { path: '/gone' }]);
  });

  it('supports a manual notFound() call and ignores it when the opt-in is off', async () => {
    start({ autoEvents: { notFound: true } });
    tracker!.notFound();
    tracker!.notFound();
    await drain();
    expect(named('404')).toHaveLength(1);
    tracker!.destroy();
    start();
    tracker!.notFound();
    await drain();
    expect(named('404')).toHaveLength(0);
  });
});

describe('video engagement', () => {
  it('distinguishes streams locally without sending source queries', async () => {
    start({ autoEvents: { video: true } });
    const video = element('video');
    for (const id of ['one', 'two', 'two']) {
      video.src = `/stream?id=${id}`;
      video.dispatchEvent(new Event('play'));
      video.dispatchEvent(new Event('ended'));
    }
    await drain();
    expect(named('video').map(e => e.properties?.action)).toEqual(['play', 'complete', 'play', 'complete']);
    expect(JSON.stringify(sent)).not.toContain('?id=');
  });

  it('counts a new source on a reused SPA video, but not repeated play', async () => {
    start({ autoEvents: { video: true } });
    const video = element('video', { src: '/one.mp4' });
    video.dispatchEvent(new Event('play'));
    history.pushState({}, '', '/next');
    video.src = '/two.mp4';
    video.dispatchEvent(new Event('play'));
    video.dispatchEvent(new Event('play'));
    await drain();
    expect(named('video')).toHaveLength(2);
  });

  it('records play, progress milestones and completion once per video', async () => {
    start({ autoEvents: { video: true } });
    const video = element('video', { src: `/media/intro.mp4?token=${secret()}` });
    Object.defineProperty(video, 'duration', { value: 100, configurable: true });
    const at = (time: number, type: string) => {
      Object.defineProperty(video, 'currentTime', { value: time, configurable: true });
      video.dispatchEvent(new Event(type));
    };
    at(0, 'play');
    at(0, 'play');
    at(30, 'timeupdate');
    at(55, 'timeupdate');
    at(60, 'timeupdate');
    at(100, 'ended');
    await drain();
    expect(named('video').map((event) => event.properties)).toEqual([
      { action: 'play', src: `${location.origin}/media/intro.mp4`, duration: 100 },
      { action: 'progress', progress: 25, src: `${location.origin}/media/intro.mp4`, duration: 100 },
      { action: 'progress', progress: 50, src: `${location.origin}/media/intro.mp4`, duration: 100 },
      { action: 'complete', src: `${location.origin}/media/intro.mp4`, duration: 100 }
    ]);
  });
});

describe('consent and payload size', () => {
  it('does not expose free text, credentials or query values in automatic payloads', async () => {
    const value = secret();
    history.replaceState({}, '', `/start?q=${value}`);
    document.title = value;
    start({ autoEvents: { errors: true, outbound: true } });
    const rejection = Object.assign(new Event('unhandledrejection'), { reason: `invalid input ${value}` });
    window.dispatchEvent(rejection);
    click(element('a', { href: `https://user:${value}@outside.test/reset/${value}` }));
    await drain();
    document.title = '';
    expect(named('js_error')).toHaveLength(1);
    expect(JSON.stringify(sent)).not.toContain(value);
  });

  it('does not turn private paths into home page visits', async () => {
    history.replaceState({}, '', `/reset/${secret()}`);
    start({ autoEvents: { notFound: true } });
    tracker!.notFound();
    await drain();
    expect(sent).toHaveLength(0);
  });

  it('invalidates in-flight retries even after re-consent', async () => {
    let valid: (() => boolean) | undefined;
    const send = vi.fn(async (_url: string, _body: unknown, check?: () => boolean) => {
      valid = check;
      return false;
    });
    start({ autoTrack: false, autoEvents: { cta: true }, transport: send });
    click(element('button', { 'data-slimlytics-cta': 'start' }));
    const pending = tracker!.flush();
    tracker!.consent(false);
    tracker!.consent(true);
    await pending;
    await tracker!.flush();
    expect(valid?.()).toBe(false);
    expect(send).toHaveBeenCalledTimes(1);
  });
  it('sends no automatic events without consent and stops after consent is withdrawn', async () => {
    const all = { outbound: true, downloads: true, forms: true, scroll: true, cta: true, errors: true, notFound: true, video: true };
    const transport = start({ consent: 'denied', autoEvents: all });
    click(element('a', { href: 'https://outside.test/' }));
    click(element('button', { 'data-slimlytics-cta': 'x' }));
    window.dispatchEvent(new ErrorEvent('error', { message: 'boom' }));
    tracker!.notFound();
    await drain();
    expect(transport).not.toHaveBeenCalled();
    tracker!.consent('granted');
    click(element('button', { 'data-slimlytics-cta': 'y' }));
    await drain();
    expect(named('cta_click')).toHaveLength(1);
    tracker!.consent('denied');
    click(element('button', { 'data-slimlytics-cta': 'z' }));
    await drain();
    expect(named('cta_click')).toHaveLength(1);
  });

  it('keeps every automatic event payload small even with hostile input', async () => {
    const huge = 'q'.repeat(10_000);
    start({ autoEvents: { outbound: true, forms: true, cta: true, errors: true, notFound: true } });
    click(element('a', { href: `https://outside.test/${huge}` }));
    click(element('button', { 'data-slimlytics-cta': huge }));
    element('form', { id: huge }).dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    window.dispatchEvent(new ErrorEvent('error', { message: huge, filename: `https://cdn.test/${huge}.js` }));
    await drain();
    const automatic = sent.filter((event) => event.type === 'event');
    expect(automatic).toHaveLength(4);
    for (const event of automatic) {
      expect(JSON.stringify(event.properties).length).toBeLessThanOrEqual(1024);
      expect(JSON.stringify(toCollectInput(event)).length).toBeLessThanOrEqual(4096);
    }
  });
});
