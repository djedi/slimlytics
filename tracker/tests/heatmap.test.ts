import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createTracker, heatmapOptionsFromScript, toCollectInput, type Tracker, type TrackerEvent, type TrackerOptions } from '../src/index';
import { HEATMAP_COLUMNS, HEATMAP_ROWS, heatmapCell, heatmapPath, heatmapViewport } from '../src/heatmap';
import fixture from './fixtures/heatmap.json';

const random = () => crypto.randomUUID();
let tracker: Tracker | undefined;
let sent: TrackerEvent[];

interface Layout { innerWidth?: number; innerHeight?: number; width?: number; height?: number; scrollX?: number; scrollY?: number }
function layout({ innerWidth = 1440, innerHeight = 800, width = innerWidth, height = 2000, scrollX = 0, scrollY = 0 }: Layout = {}) {
  Object.assign(window, { innerWidth, innerHeight });
  for (const [target, key, value] of [
    [window, 'scrollX', scrollX], [window, 'scrollY', scrollY],
    [document.documentElement, 'scrollWidth', width], [document.documentElement, 'scrollHeight', height]
  ] as const) Object.defineProperty(target, key, { value, configurable: true });
}
function start(options: Partial<TrackerOptions> = {}) {
  sent = [];
  tracker = createTracker({
    writeKey: random(), autoTrack: false, batchInterval: 60_000, batchSize: 100,
    heatmap: { pages: ['/pricing', '/features'], sampleRate: 1 },
    transport: async (_url, payload) => { sent.push(...payload.events); return true; },
    ...options
  });
  return tracker;
}
const heat = () => sent.filter((event) => event.name === '$heatmap');
function click(target: Element, clientX = 720, clientY = 200, init: MouseEventInit = {}) {
  target.dispatchEvent(new MouseEvent('click', { bubbles: true, composed: true, detail: 1, clientX, clientY, ...init }));
}
function setVisibility(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
}
function hide() {
  setVisibility('hidden');
  document.dispatchEvent(new Event('visibilitychange'));
}
const el = (html: string) => {
  document.body.insertAdjacentHTML('beforeend', html);
  return document.body.lastElementChild!;
};

beforeEach(() => {
  document.body.innerHTML = '';
  localStorage.clear();
  layout();
  setVisibility('visible');
  Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
  Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
  Object.defineProperty(navigator, 'webdriver', { value: false, configurable: true });
  history.replaceState({}, '', '/pricing');
});
afterEach(() => {
  tracker?.destroy();
  tracker = undefined;
  document.body.removeAttribute('data-slimlytics-ignore');
  history.replaceState({}, '', '/');
});

describe('grid alignment fixtures', () => {
  it('uses the shared grid', () => {
    expect([HEATMAP_COLUMNS, HEATMAP_ROWS]).toEqual([fixture.columns, fixture.rows]);
  });
  it.each(fixture.alignment)('$name', (item) => {
    const [width, height] = item.page;
    const [scrollX, scrollY] = item.scroll;
    const [clientX, clientY] = item.client;
    expect(heatmapViewport(item.innerWidth)).toBe(item.viewport);
    expect(heatmapCell({ clientX, clientY, scrollX, scrollY, width, height, pinned: item.pinned }))
      .toBe(item.row * fixture.columns + item.column);
  });
  it.each(fixture.viewports)('%i px is %s', (width, viewport) => {
    expect(heatmapViewport(width as number)).toBe(viewport);
  });
  it('drops positions outside the page and unmeasured pages', () => {
    const at = { clientX: 10, clientY: 10, scrollX: 0, scrollY: 0, width: 100, height: 100 };
    expect(heatmapCell({ ...at, clientX: -1 })).toBeUndefined();
    expect(heatmapCell({ ...at, clientY: 101 })).toBeUndefined();
    expect(heatmapCell({ ...at, height: 0 })).toBeUndefined();
    expect(heatmapCell({ ...at, clientX: NaN })).toBeUndefined();
  });
});

describe('page eligibility fixtures', () => {
  it.each(fixture.eligiblePaths)('accepts %s', (path, normalized) => expect(heatmapPath(path)).toBe(normalized));
  it.each(fixture.refusedPaths)('refuses "%s"', (path) => expect(heatmapPath(path)).toBeUndefined());
});

describe('heatmap collection', () => {
  it.each(['initial', 'settle', 'scroll', 'resize'])('discards an unfocused sensitive surface at %s even after removal', (phase) => {
    vi.useFakeTimers();
    try {
      const field = document.createElement('input');
      field.autocomplete = 'cc-number';
      if (phase === 'initial') document.body.append(field);
      start({ autoTrack: true });
      if (phase !== 'initial') document.body.append(field);
      if (phase === 'settle') {
        window.dispatchEvent(new Event('load'));
        vi.advanceTimersByTime(500);
      } else if (phase !== 'initial') window.dispatchEvent(new Event(phase));
      field.remove();
      if (phase === 'settle' || phase === 'scroll') history.pushState({}, '', '/about');
      hide();
      expect(heat()).toEqual([]);
    } finally { vi.useRealTimers(); }
  });

  it('discards a visit when a password dialog opens and closes', () => {
    start();
    const field = el('<input type="password">');
    click(field);
    field.remove();
    hide();
    expect(heat()).toEqual([]);
  });

  it('does not mix viewport classes', () => {
    start();
    layout({ innerWidth: 390 });
    hide();
    expect(heat()).toEqual([]);
  });

  it('does not treat a hash router checkout as the public page', () => {
    history.replaceState({}, '', '/pricing#/checkout');
    start();
    hide();
    expect(heat()).toEqual([]);
  });
  it('is off unless pages are listed', () => {
    for (const heatmap of [undefined, { pages: [] }, { pages: ['/login'] }]) {
      start({ heatmap });
      click(el('<a>x</a>'));
      hide();
      expect(heat()).toHaveLength(0);
      setVisibility('visible');
      tracker!.destroy();
    }
  });

  it('sends one report of sorted, distinct cells and the deepest row', () => {
    start();
    const target = el('<div>plans</div>');
    click(target, 1000, 700);
    click(target);
    click(target);
    layout({ scrollY: 700 });
    window.dispatchEvent(new Event('scroll'));
    layout({ scrollY: 0 });
    hide();
    window.dispatchEvent(new Event('pagehide'));
    expect(heat()).toHaveLength(1);
    expect(heat()[0].url).toBe(`${location.origin}/pricing`);
    expect(heat()[0].properties).toEqual({ viewport: 'desktop', clicks: '25,76', depth: 14 });
  });

  it('puts only the path and bins on the wire: no DOM, text, title, time or identifier', () => {
    const secret = random();
    document.title = secret;
    history.replaceState({}, '', `/pricing?email=${secret}#${secret}`);
    start();
    click(el(`<a id="${secret}" class="${secret}" href="/x?${secret}" aria-label="${secret}">${secret}</a>`));
    hide();
    const wire = toCollectInput(heat()[0]);
    expect(wire).toEqual({ name: '$heatmap', url: `${location.origin}/pricing`, properties: { viewport: 'desktop', clicks: '25', depth: 7 } });
    expect(JSON.stringify(wire)).not.toContain(secret);
    expect(JSON.stringify(wire)).not.toContain(heat()[0].id);
  });

  it('ignores pages that are not listed, and starts and ends reports with SPA navigation', () => {
    history.replaceState({}, '', '/about');
    start({ autoTrack: true });
    click(el('<p>about</p>'));
    history.pushState({}, '', '/pricing');
    click(el('<p>pricing</p>'));
    history.pushState({}, '', '/features');
    click(el('<p>features</p>'), 10, 10);
    hide();
    expect(heat().map((event) => [new URL(event.url).pathname, event.properties?.clicks])).toEqual([['/pricing', '25'], ['/features', '0']]);
  });

  it('samples page views before recording anything', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.5);
    start({ heatmap: { pages: ['/pricing'], sampleRate: 0.4 } });
    click(el('<p>x</p>'));
    hide();
    expect(heat()).toHaveLength(0);
    tracker!.destroy();
    setVisibility('visible');
    start({ heatmap: { pages: ['/pricing'], sampleRate: 0.6 } });
    hide();
    expect(heat()).toHaveLength(1);
  });

  it.each([
    '<input>', '<textarea></textarea>', '<select><option>x</option></select>', '<label>x</label>',
    '<form><button>x</button></form>', '<div contenteditable="true">x</div>', '<div role="textbox">x</div>',
    '<iframe></iframe>', '<div data-slimlytics-ignore><a>x</a></div>'
  ])('never records clicks in %s', (html) => {
    start();
    const root = el(html);
    click(root.querySelector('button,option,a') ?? root);
    hide();
    expect(heat()[0].properties?.clicks).toBe('');
  });

  it.each(['password', 'cc-number', 'one-time-code', 'closed'])('drops the entire sample for nested shadow surfaces: %s', (kind) => {
    start();
    click(el('<p>public</p>'));
    const outer = el('<div></div>');
    const root = outer.attachShadow({ mode: 'open' });
    const inner = root.appendChild(document.createElement('private-field'));
    const shadow = inner.attachShadow({ mode: kind === 'closed' ? 'closed' : 'open' });
    shadow.innerHTML = kind === 'password' ? '<input type="password">' : `<input autocomplete="${kind}">`;
    if (kind === 'password') {
      shadow.querySelector('input')!.dispatchEvent(new Event('focusin', { bubbles: true, composed: true }));
      outer.remove();
    }
    hide();
    expect(heat()).toEqual([]);
  });

  it('looks inside open shadow roots for sensitive fields', () => {
    start();
    const host = el('<x-field></x-field>');
    host.attachShadow({ mode: 'open' }).innerHTML = '<input><b>ok</b>';
    click(host.shadowRoot!.querySelector('input')!);
    click(host.shadowRoot!.querySelector('b')!, 10, 10);
    hide();
    expect(heat()[0].properties?.clicks).toBe('0');
  });

  it.each(['<input type="password">', '<input autocomplete="cc-number">', '<input autocomplete="one-time-code">'])(
    'reports nothing at all from a page showing %s', (html) => {
      start();
      click(el('<p>x</p>'));
      el(html);
      hide();
      expect(heat()).toHaveLength(0);
    });

  it('skips keyboard, secondary and stuck-header clicks, and anchors fixed elements to the top', () => {
    layout({ scrollY: 1200 });
    start();
    click(el('<b>keyboard</b>'), 720, 200, { detail: 0 });
    click(el('<b>right</b>'), 720, 200, { button: 2 });
    click(el('<b style="position:sticky">sticky</b>'));
    click(el('<nav style="position:fixed"><a>nav</a></nav>').querySelector('a')!, 72, 20);
    hide();
    expect(heat()[0].properties?.clicks).toBe('0');
  });

  it('bounds the cells one page view can report', () => {
    start();
    const target = el('<p>x</p>');
    for (let row = 0; row < 20; row++) for (let column = 0; column < 10; column++) click(target, column * 144 + 1, row * 100 + 1);
    hide();
    expect(String(heat()[0].properties?.clicks).split(',')).toHaveLength(40);
  });
});

describe('heatmap opt-out', () => {
  it('honours DNT for heatmaps even when other analytics ignore it', () => {
    Object.defineProperty(navigator, 'doNotTrack', { value: '1', configurable: true });
    start({ respectDnt: false });
    click(el('<p>x</p>'));
    hide();
    expect(heat()).toHaveLength(0);
  });

  it('honours GPC, DNT, automation and ignored documents', () => {
    const block: Array<() => void> = [
      () => Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true }),
      () => Object.defineProperty(navigator, 'doNotTrack', { value: '1', configurable: true }),
      () => Object.defineProperty(navigator, 'webdriver', { value: true, configurable: true }),
      () => document.body.setAttribute('data-slimlytics-ignore', ''),
      () => localStorage.setItem('slimlytics_ignore', 'true')
    ];
    // Applied after recording started: what was held in memory must be dropped too.
    for (const apply of block) {
      start();
      click(el('<p>x</p>'));
      apply();
      hide();
      expect(heat()).toHaveLength(0);
      tracker!.destroy();
      document.body.removeAttribute('data-slimlytics-ignore');
      localStorage.clear();
      setVisibility('visible');
      for (const key of ['globalPrivacyControl', 'webdriver']) Object.defineProperty(navigator, key, { value: false, configurable: true });
      Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
    }
  });

  it('waits for consent, and revoking drops the page view for good', () => {
    start({ consent: 'denied' });
    const target = el('<p>x</p>');
    click(target);
    tracker!.consent('granted');
    click(target, 10, 10);
    hide();
    expect(heat().map((event) => event.properties?.clicks)).toEqual(['0']);
    tracker!.destroy();
    setVisibility('visible');

    start();
    click(target);
    tracker!.consent('denied');
    tracker!.consent('granted');
    click(target);
    hide();
    expect(heat()).toHaveLength(0);
  });

  it('keeps one page view when a framework recreates the tracker', () => {
    const writeKey = random();
    start({ writeKey });
    click(el('<p>x</p>'));
    tracker!.destroy();
    start({ writeKey });
    click(el('<p>y</p>'), 10, 10);
    hide();
    expect(heat().map((event) => event.properties?.clicks)).toEqual(['0,25']);
    tracker!.destroy();
    setVisibility('visible');
    start({ writeKey });
    hide();
    expect(heat()).toHaveLength(0);
  });

  it('never retries a failed report, so it cannot be counted twice', () => {
    vi.useFakeTimers();
    try {
      const transport = vi.fn(async () => false);
      start({ transport });
      hide();
      vi.advanceTimersByTime(3_600_000);
      expect(transport).toHaveBeenCalledTimes(1);
    } finally { vi.useRealTimers(); }
  });

  it('stops listening when destroyed', () => {
    start();
    tracker!.destroy();
    click(el('<p>x</p>'));
    hide();
    expect(heat()).toHaveLength(0);
  });
});

describe('script attributes', () => {
  const script = (attributes: Record<string, string>) => {
    const node = document.createElement('script');
    for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
    return node;
  };
  it('needs an explicit page list and defaults to a 10% sample', () => {
    expect(heatmapOptionsFromScript(null)).toEqual({});
    expect(heatmapOptionsFromScript(script({}))).toEqual({});
    expect(heatmapOptionsFromScript(script({ 'data-heatmap-pages': '/, /pricing' }))).toEqual({ heatmap: { pages: ['/', '/pricing'], sampleRate: 0.1 } });
    expect(heatmapOptionsFromScript(script({ 'data-heatmap-pages': '/', 'data-heatmap-sample': '0' }))).toEqual({ heatmap: { pages: ['/'], sampleRate: 0 } });
    expect(heatmapOptionsFromScript(script({ 'data-heatmap-pages': '/', 'data-heatmap-sample': 'lots' })).heatmap?.sampleRate).toBe(0.1);
  });
});
