import { getNextAnalytics, resetNextAnalytics } from '../src/nextjs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  computeCls,
  computeInp,
  createTracker,
  webVitalsOptionsFromScript,
  type Tracker,
  type TrackerEvent,
  type TrackerOptions
} from '../src/index';

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

type Entry = Record<string, unknown>;
/** Minimal PerformanceObserver double: records observed types and lets tests emit entries. */
class FakeObserver {
  static supportedEntryTypes: string[] = ['largest-contentful-paint', 'layout-shift', 'event', 'first-input'];
  static instances: FakeObserver[] = [];
  types: string[] = [];
  disconnected = false;
  constructor(private readonly callback: (list: { getEntries(): Entry[] }) => void) {}
  observe(options: { type: string }) {
    this.types.push(options.type);
    if (!FakeObserver.instances.includes(this)) FakeObserver.instances.push(this);
  }
  disconnect() { this.disconnected = true; }
  takeRecords(): Entry[] { return []; }
  deliver(entries: Entry[]) { this.callback({ getEntries: () => entries }); }
}
function emit(type: string, entries: Entry[]) {
  for (const observer of FakeObserver.instances) {
    if (!observer.disconnected && observer.types.includes(type)) observer.deliver(entries.map((entry) => ({ entryType: type, ...entry })));
  }
}
const observedTypes = () => FakeObserver.instances.filter((o) => !o.disconnected).flatMap((o) => o.types);

function setVisibility(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
}
function hide() {
  setVisibility('hidden');
  document.dispatchEvent(new Event('visibilitychange'));
}

let tracker: Tracker | undefined;
let sent: TrackerEvent[];
function start(options: Partial<TrackerOptions> = {}) {
  sent = [];
  tracker = createTracker({
    writeKey: 'wk',
    autoTrack: false,
    batchInterval: 60_000,
    batchSize: 100,
    transport: async (_url, payload) => { sent.push(...payload.events); return true; },
    ...options
  });
  return tracker;
}
const vitals = () => sent.filter((event) => event.name === 'web_vital');
const byMetric = () => Object.fromEntries(vitals().map((event) => [event.properties?.metric, event.properties?.value]));

beforeEach(() => {
  FakeObserver.instances = [];
  FakeObserver.supportedEntryTypes = ['largest-contentful-paint', 'layout-shift', 'event', 'first-input'];
  vi.stubGlobal('PerformanceObserver', FakeObserver);
  vi.stubGlobal('performance', { interactionCount: 2, getEntriesByType: () => [{ name: 'visible', startTime: 0 }] });
  Object.defineProperty(navigator, 'doNotTrack', { value: '0', configurable: true });
  Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
  setVisibility('visible');
  history.replaceState({}, '', '/landing');
});
afterEach(() => {
  resetNextAnalytics();
  tracker?.destroy();
  tracker = undefined;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('web vitals collection', () => {
  it('keeps one landing measurement before and after Next.js tuning', () => {
    sent = [];
    const options: TrackerOptions = {
      writeKey: '00000000-0000-4000-8000-000000000169', webVitals: true,
      transport: async (_, payload) => { sent.push(...payload.events); return true; }
    };
    getNextAnalytics(options);
    emit('largest-contentful-paint', [{ startTime: 123 }]);
    history.pushState({}, '', '/pricing');
    getNextAnalytics({ ...options, batchSize: 3 });
    hide();
    setVisibility('visible');
    getNextAnalytics({ ...options, autoEvents: { forms: true } });
    hide();
    expect(vitals().map(e => e.properties?.metric)).toEqual(['LCP', 'CLS']);
    expect(byMetric().LCP).toBe(123);
    expect(vitals().every(e => new URL(e.url).pathname === '/landing')).toBe(true);
  });

  it('is off unless explicitly enabled', async () => {
    start();
    expect(FakeObserver.instances).toHaveLength(0);
    hide();
    await tick();
    expect(vitals()).toHaveLength(0);
  });

  it('reports LCP, INP and CLS once per page, attributed to the landing page', async () => {
    start({ webVitals: true });
    expect(new Set(observedTypes())).toEqual(new Set(['largest-contentful-paint', 'layout-shift', 'event', 'first-input']));
    emit('largest-contentful-paint', [{ startTime: 1200.4 }]);
    emit('largest-contentful-paint', [{ startTime: 2480.6 }]);
    emit('layout-shift', [{ startTime: 100, value: 0.05, hadRecentInput: false }]);
    emit('layout-shift', [{ startTime: 300, value: 0.5, hadRecentInput: true }]);
    emit('layout-shift', [{ startTime: 500, value: 0.1, hadRecentInput: false }]);
    emit('event', [
      { interactionId: 7, duration: 96, startTime: 3000 },
      { interactionId: 7, duration: 180, startTime: 3001 },
      { interactionId: 8, duration: 64, startTime: 5000 },
      { interactionId: 0, duration: 900, startTime: 6000 }
    ]);
    history.replaceState({}, '', '/elsewhere');
    hide();
    await tick();
    await tracker!.flush();
    expect(byMetric()).toEqual({ LCP: 2481, CLS: 0.15, INP: 180 });
    for (const event of vitals()) {
      expect(event.url).toBe(`${location.origin}/landing`);
      expect(Object.keys(event.properties ?? {}).sort()).toEqual(['metric', 'value']);
    }
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(3);
  });

  it('dispatches all vitals immediately while the initial pageview is pending', async () => {
    let finish!: (ok: boolean) => void;
    const pending = new Promise<boolean>((resolve) => { finish = resolve; });
    start({ webVitals: true, autoTrack: true, batchSize: 1, transport: async (_, payload) => {
      sent.push(...payload.events);
      return payload.events[0].type === 'page' ? pending : true;
    } });
    emit('largest-contentful-paint', [{ startTime: 900 }]);
    emit('event', [{ interactionId: 7, duration: 88 }]);
    hide();
    window.dispatchEvent(new Event('pagehide'));
    finish(true);
    expect(byMetric()).toEqual({ LCP: 900, INP: 88, CLS: 0 });
    await tracker!.flush();
    await tracker!.flush();
    expect(vitals()).toHaveLength(3);
  });

  it('retries only failed measurements, including after another partial failure', async () => {
    vi.useFakeTimers();
    try {
      const attempts: string[] = [];
      const ids: string[] = [];
      vi.stubGlobal('fetch', async (_: string, init: RequestInit) => {
        ids.push(JSON.parse(String(init.body)).eventId);
        const metric = JSON.parse(String(init.body)).properties.metric;
        attempts.push(metric);
        return { ok: metric === 'LCP' || attempts.length > 5 || (metric === 'INP' && attempts.length > 3), status: 503 };
      });
      start({ webVitals: true, transport: undefined, batchInterval: 50 });
      emit('largest-contentful-paint', [{ startTime: 900 }]);
      emit('event', [{ interactionId: 7, duration: 88 }]);
      hide();
      await vi.advanceTimersByTimeAsync(1000);
      expect(attempts).toEqual(['LCP', 'INP', 'CLS', 'INP', 'CLS', 'CLS']);
      expect(new Set(ids).size).toBe(3);
      expect(ids.slice(3)).toEqual([ids[1], ids[2], ids[2]]);
    } finally { vi.useRealTimers(); }
  });

  it('discards pending retries when GPC is enabled', async () => {
    vi.useFakeTimers();
    try {
      const transport = vi.fn(async () => false);
      start({ webVitals: true, transport, batchInterval: 50 });
      hide();
      await vi.advanceTimersByTimeAsync(1);
      Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true });
      await vi.advanceTimersByTimeAsync(1000);
      expect(transport).toHaveBeenCalledTimes(1);
    } finally { vi.useRealTimers(); }
  });

  it('does not retry failed lifecycle delivery across consent revocation', async () => {
    const transport = vi.fn(async () => false);
    start({ webVitals: true, transport });
    hide();
    tracker!.consent('denied');
    tracker!.consent('granted');
    await tick();
    await tracker!.flush();
    expect(transport).toHaveBeenCalledTimes(1);
  });

  it('keeps the initial pageview timestamp across midnight', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-12-20T23:59:50Z'));
      start({ webVitals: true, autoTrack: true });
      await tracker!.flush();
      vi.setSystemTime(new Date('2026-12-21T00:01:00Z'));
      hide();
      expect(vitals()[0]?.timestamp).toBe('2026-12-20T23:59:50.000Z');
    } finally { vi.useRealTimers(); }
  });

  it('reports on pagehide as well and stops observing afterwards', async () => {
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 900 }]);
    window.dispatchEvent(new Event('pagehide'));
    await tick();
    await tracker!.flush();
    expect(byMetric()).toEqual({ LCP: 900, CLS: 0 });
    expect(observedTypes()).toHaveLength(0);
  });

  it('ignores LCP after the first input and when the page loaded in the background', async () => {
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 700 }]);
    window.dispatchEvent(new Event('keydown'));
    emit('largest-contentful-paint', [{ startTime: 4000 }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(byMetric().LCP).toBe(700);
    tracker!.destroy();

    setVisibility('hidden');
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 700 }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(byMetric().LCP).toBeUndefined();
  });

  it.each([
    { history: [{ name: 'hidden', startTime: 0 }, { name: 'visible', startTime: 500 }], expected: { CLS: 0 } },
    { history: [{ name: 'visible', startTime: 500 }], expected: { CLS: 0 } },
    { history: [], expected: { CLS: 0 } },
    { history: [{ name: 'visible', startTime: 0 }, { name: 'hidden', startTime: 500 }, { name: 'visible', startTime: 900 }], expected: { CLS: 0, LCP: 400 } }
  ])('checks visibility history before accepting buffered LCP: $history', ({ history, expected }) => {
    vi.stubGlobal('performance', { getEntriesByType: (type: string) => type === 'visibility-state' ? history : [] });
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 400 }, { startTime: 500 }, { startTime: 1200 }]);
    hide();
    expect(byMetric()).toEqual(expected);
  });

  it('samples page loads before observing anything', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.9);
    start({ webVitals: { sampleRate: 0.25 } });
    expect(FakeObserver.instances).toHaveLength(0);
    tracker!.destroy();

    vi.spyOn(Math, 'random').mockReturnValue(0.1);
    start({ webVitals: { sampleRate: 0.25 } });
    expect(FakeObserver.instances.length).toBeGreaterThan(0);
  });

  it('treats out-of-range sample rates safely', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0);
    start({ webVitals: { sampleRate: 0 } });
    expect(FakeObserver.instances).toHaveLength(0);
    tracker!.destroy();
    start({ webVitals: { sampleRate: Number.NaN } });
    expect(FakeObserver.instances).toHaveLength(0);
  });

  it('sends nothing without consent, under GPC, or for an ignored document', async () => {
    start({ webVitals: true, consent: 'denied' });
    emit('largest-contentful-paint', [{ startTime: 900 }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(0);
    tracker!.destroy();

    setVisibility('visible');
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: true, configurable: true });
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 900 }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(0);
    tracker!.destroy();

    setVisibility('visible');
    Object.defineProperty(navigator, 'globalPrivacyControl', { value: false, configurable: true });
    document.body.setAttribute('data-slimlytics-ignore', '');
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 900 }]);
    hide();
    await tick();
    await tracker!.flush();
    document.body.removeAttribute('data-slimlytics-ignore');
    expect(vitals()).toHaveLength(0);
  });

  it('never observes or replays a denied load after consent changes', async () => {
    start({ webVitals: true, consent: 'denied' });
    expect(observedTypes()).toHaveLength(0);
    emit('largest-contentful-paint', [{ startTime: 1500 }]);
    tracker!.consent('granted');
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(0);
  });

  it('discards the document on revocation even if granted again', async () => {
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 1500 }]);
    tracker!.consent('denied');
    expect(observedTypes()).toHaveLength(0);
    tracker!.consent('granted');
    hide();
    await tick();
    expect(vitals()).toHaveLength(0);
  });

  it('drains pending entries before input and pagehide', async () => {
    start({ webVitals: true });
    for (const observer of FakeObserver.instances) {
      const record = observer.types[0] === 'largest-contentful-paint' ? { startTime: 1111 } :
        observer.types[0] === 'layout-shift' ? { startTime: 1234, value: 0.03 } : null;
      if (record) vi.spyOn(observer, 'takeRecords').mockReturnValueOnce([record]);
    }
    window.dispatchEvent(new Event('keydown'));
    hide();
    await tick();
    expect(byMetric()).toEqual({ LCP: 1111, CLS: 0.03 });
  });

  it('degrades quietly in browsers without PerformanceObserver', async () => {
    vi.stubGlobal('PerformanceObserver', undefined);
    expect(() => start({ webVitals: true })).not.toThrow();
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(0);
  });

  it('reports only the metrics the browser supports', async () => {
    FakeObserver.supportedEntryTypes = ['layout-shift'];
    start({ webVitals: true });
    expect(observedTypes()).toEqual(['layout-shift']);
    emit('layout-shift', [{ startTime: 10, value: 0.02, hadRecentInput: false }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(byMetric()).toEqual({ CLS: 0.02 });
  });

  it('survives observers that throw when observing', async () => {
    class Throwing extends FakeObserver {
      observe(): void { throw new Error('unsupported'); }
    }
    vi.stubGlobal('PerformanceObserver', Throwing);
    expect(() => start({ webVitals: true })).not.toThrow();
    hide();
    await tick();
    await tracker!.flush();
    expect(vitals()).toHaveLength(0);
  });

  it('counts fast interactions that did not produce event entries', async () => {
    start({ webVitals: true });
    vi.stubGlobal('performance', { interactionCount: 100 });
    emit('event', [600, 320, 80].map((duration, i) => ({ interactionId: i + 1, duration })));
    hide();
    await tick();
    expect(byMetric().INP).toBe(80);
  });

  it('does not substitute a lone outlier for an unobserved rank', async () => {
    start({ webVitals: true });
    vi.stubGlobal('performance', { interactionCount: 100 });
    emit('event', [{ interactionId: 7, duration: 600 }]);
    hide();
    await tick();
    expect(byMetric().INP).toBeUndefined();
  });

  it('withholds INP without a count because trailing fast interactions are invisible', () => {
    vi.stubGlobal('performance', {});
    start({ webVitals: true });
    emit('event', [{ interactionId: 7, duration: 600 }]);
    hide();
    expect(byMetric()).toEqual({ CLS: 0 });
  });

  it('keeps late slow interactions', async () => {
    vi.stubGlobal('performance', { interactionCount: 600 });
    start({ webVitals: true });
    emit('event', Array.from({ length: 500 }, (_, i) => ({ interactionId: 7 * (i + 1), duration: 48 })));
    emit('event', Array.from({ length: 20 }, (_, i) => ({ interactionId: 7 * (600 - i), duration: 2000 - i * 8 })));
    hide();
    await tick();
    expect(byMetric().INP).toBe(1904);
  });

  it('omits INP when there were no interactions', async () => {
    start({ webVitals: true });
    emit('largest-contentful-paint', [{ startTime: 800 }]);
    hide();
    await tick();
    await tracker!.flush();
    expect(byMetric()).toEqual({ LCP: 800, CLS: 0 });
  });

  it('disconnects observers on destroy', () => {
    start({ webVitals: true });
    tracker!.destroy();
    expect(observedTypes()).toHaveLength(0);
  });
});

describe('web vitals math', () => {
  it('uses the worst session window for CLS', () => {
    const shifts = [
      { startTime: 0, value: 0.1 }, { startTime: 500, value: 0.1 },
      // gap > 1s starts a new window
      { startTime: 2000, value: 0.05 }, { startTime: 2500, value: 0.05 }, { startTime: 2900, value: 0.05 }, { startTime: 3500, value: 0.1 },
      // window capped at 5s
      { startTime: 7100, value: 0.3 }
    ];
    expect(computeCls(shifts)).toBeCloseTo(0.3, 5);
    expect(computeCls([])).toBe(0);
  });

  it('approximates the 98th percentile interaction for INP', () => {
    expect(computeInp([])).toBeUndefined();
    expect(computeInp([120, 40, 300])).toBe(300);
    const many = Array.from({ length: 120 }, (_, i) => i + 1);
    // 120 interactions: skip the two worst (floor(120 / 50)).
    expect(computeInp(many)).toBe(118);
  });

  it('parses script options', () => {
    const script = document.createElement('script');
    expect(webVitalsOptionsFromScript(script)).toEqual({});
    script.dataset.webVitals = 'true';
    expect(webVitalsOptionsFromScript(script)).toEqual({ webVitals: { sampleRate: 1 } });
    script.dataset.webVitalsSample = '0.2';
    expect(webVitalsOptionsFromScript(script)).toEqual({ webVitals: { sampleRate: 0.2 } });
    script.dataset.webVitalsSample = 'lots';
    expect(webVitalsOptionsFromScript(script)).toEqual({ webVitals: { sampleRate: 1 } });
    script.dataset.webVitals = 'false';
    expect(webVitalsOptionsFromScript(script)).toEqual({});
  });
});
