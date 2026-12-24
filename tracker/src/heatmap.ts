/**
 * Opt-in aggregate heatmaps: for sampled views of explicitly listed public pages, which coarse
 * grid cells were clicked and how far down the page was seen. This is not session recording:
 * nothing about the DOM, its text, the pointer's path, timing or order is kept or sent, and
 * each cell counts at most once per page view.
 */

/** `$` keeps the name out of reach of server-sent events and unlikely in a site's own events. */
export const HEATMAP_EVENT = '$heatmap';
/** Each cell is 10% of the page's width by 5% of its height. The collector uses the same grid. */
export const HEATMAP_COLUMNS = 10;
export const HEATMAP_ROWS = 20;
const MAX_CELLS = 40;
const DEFAULT_SAMPLE_RATE = 0.1;
/** Time for late content to settle before the initial view is measured. */
const SETTLE_MS = 500;

export interface HeatmapOptions {
  /** Exact public paths, such as `/` and `/pricing`. The site must also enable them in Slimlytics. */
  pages: readonly string[];
  /** Share of page views (0–1) that record anything at all; default 0.1. */
  sampleRate?: number;
}

export type HeatmapViewport = 'mobile' | 'tablet' | 'desktop' | 'wide';

/** Pages of different widths are laid out differently, so each class has its own grid. */
export function heatmapViewport(width: number): HeatmapViewport {
  return width < 768 ? 'mobile' : width < 1024 ? 'tablet' : width < 1600 ? 'desktop' : 'wide';
}

// Compared with each path segment, without its extension, `-` and `_`. Keep in step with
// `heatmaps.rs`; tests/fixtures/heatmap.json checks both.
const PRIVATE_SEGMENTS = new Set(('login logout logon signin signup signout sso oauth oauth2 register registration '
  + 'account accounts admin administrator wpadmin wplogin app dashboard portal profile profiles settings preferences '
  + 'checkout cart basket payment payments pay billing invoice invoices order orders user users member members '
  + 'message messages inbox unsubscribe').split(' '));
const PRIVATE_WORDS = /reset|password|token|invite|verify|auth|secret|magic/i;

/** The normalized path, or undefined when a page must never have a heatmap. */
export function heatmapPath(path: string): string | undefined {
  const normalized = path.replace(/\/+$/, '') || (path ? '/' : '');
  if (!normalized.startsWith('/') || normalized.length > 512) return undefined;
  const refused = normalized.split('/').some((part) => !/^[a-z0-9._-]{0,32}$/i.test(part)
    || PRIVATE_WORDS.test(part)
    || PRIVATE_SEGMENTS.has(part.toLowerCase().split('.')[0].replace(/[-_]/g, ''))
    // Record numbers and hexadecimal ids identify one person's or customer's page.
    || /\d{6}/.test(part) || /^(?=.*\d)[0-9a-f-]{16,}$/i.test(part));
  return refused ? undefined : normalized;
}

export interface HeatmapPoint {
  clientX: number; clientY: number; scrollX: number; scrollY: number; width: number; height: number;
  /** The element is fixed to the viewport, so it belongs where it sits on the unscrolled page. */
  pinned?: boolean;
}

/** Grid cell (row × columns + column) of a click, relative to the whole page. */
export function heatmapCell(point: HeatmapPoint): number | undefined {
  const x = (point.clientX + (point.pinned ? 0 : point.scrollX)) / point.width;
  const y = (point.clientY + (point.pinned ? 0 : point.scrollY)) / point.height;
  if (!(x >= 0 && x <= 1 && y >= 0 && y <= 1)) return undefined;
  const at = (ratio: number, size: number) => Math.min(size - 1, Math.floor(ratio * size));
  return at(y, HEATMAP_ROWS) * HEATMAP_COLUMNS + at(x, HEATMAP_COLUMNS);
}

/** Options from `data-heatmap-pages="/,/pricing"` and `data-heatmap-sample="0.25"`. */
export function heatmapOptionsFromScript(script: HTMLScriptElement | null | undefined): { heatmap?: HeatmapOptions } {
  const pages = (script?.dataset.heatmapPages ?? '').split(',').map((page) => page.trim()).filter(Boolean);
  if (!pages.length) return {};
  const raw = script?.dataset.heatmapSample;
  const rate = Number(raw);
  return { heatmap: { pages, sampleRate: raw && rate >= 0 && rate <= 1 ? rate : DEFAULT_SAMPLE_RATE } };
}

/** Clicks on, in or around anything that takes input say something about what was entered. */
const SENSITIVE_ELEMENTS = 'input,textarea,select,option,label,form,fieldset,iframe,object,embed,'
  + '[contenteditable]:not([contenteditable="false"]),[role="textbox"],[role="searchbox"],[role="combobox"],'
  + '[role="spinbutton"],[role="listbox"],[role="option"],[data-slimlytics-ignore]';
/** A page showing any of these is a credential or payment surface, whatever its address. */
const SENSITIVE_PAGE = 'input[type="password"],[autocomplete*="cc-"],[autocomplete*="one-time-code"],'
  + '[autocomplete*="current-password"],[autocomplete*="new-password"]';

// Selectors do not cross shadow boundaries. Inspect only active sampled views.
function sensitivePage(): boolean {
  const roots: (Document | ShadowRoot)[] = [document];
  while (roots.length) {
    const root = roots.pop()!;
    if (root.querySelector(SENSITIVE_PAGE)) return true;
    const elements = root.querySelectorAll('*');
    for (let i = 0; i < elements.length; i++) {
      const element = elements[i];
      const shadow = element.shadowRoot;
      if (shadow) roots.push(shadow);
      // A custom element without an accessible root may hide credentials in a closed one.
      else if (element.localName.includes('-')) return true;
    }
  }
  return false;
}

interface Visit { path: string; viewport: HeatmapViewport; cells: Set<number>; bottom: number; height: number }
interface PageState { key?: string; visit?: Visit }
// Per collector address, so recreating the tracker neither splits nor repeats a page view.
const states = new Map<string, PageState>();

export interface HeatmapHost {
  /** Identifies the site being tracked. */
  key: string;
  /** Consent, opt-outs, privacy signals and automation, checked afresh. */
  allowed(): boolean;
  send(path: string, properties: { viewport: HeatmapViewport; clicks: string; depth: number }): void;
  listen(target: EventTarget, type: string, handler: (event: Event) => void): void;
  onDispose(dispose: () => void): void;
}

export interface Heatmap {
  /** Starts or ends the page view if the address or a privacy choice changed. */
  sync(): void;
  /** Forgets the current page view; recording resumes on the next page. */
  drop(): void;
}

export function startHeatmap(options: HeatmapOptions | undefined, host: HeatmapHost): Heatmap | undefined {
  const pages = new Set((options?.pages ?? []).map(heatmapPath).filter((path) => path !== undefined));
  const rate = options?.sampleRate ?? DEFAULT_SAMPLE_RATE;
  if (!pages.size || !(rate > 0)) return undefined;
  const state = states.get(host.key) ?? {};
  states.set(host.key, state);
  let timer: number | undefined;

  const drop = () => { state.visit = undefined; };
  const usable = () => host.allowed() && !sensitivePage();
  const measure = (visit: Visit) => {
    const height = document.documentElement.scrollHeight;
    if (!height) return;
    visit.height = height;
    visit.bottom = Math.max(visit.bottom, window.scrollY + window.innerHeight);
  };
  const report = () => {
    const visit = state.visit;
    drop();
    // Without a measurement the page was left before it settled: nothing useful was seen.
    if (!visit?.height || !usable()) return;
    host.send(visit.path, {
      viewport: visit.viewport,
      clicks: [...visit.cells].sort((a, b) => a - b).join(','),
      depth: Math.min(HEATMAP_ROWS, Math.max(1, Math.ceil(visit.bottom / visit.height * HEATMAP_ROWS))) - 1
    });
  };
  const settle = () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      const visit = sync();
      if (visit) measure(visit);
    }, SETTLE_MS);
  };
  const sync = (): Visit | undefined => {
    if (state.key !== location.pathname) {
      report();
      // Undecided until collection is allowed, so granting consent can still start this page.
      state.key = undefined;
      if (!host.allowed()) return undefined;
      state.key = location.pathname;
      const path = heatmapPath(location.pathname);
      if (path !== undefined && pages.has(path) && Math.random() < rate) {
        state.visit = { path, viewport: heatmapViewport(window.innerWidth), cells: new Set(), bottom: 0, height: 0 };
        if (document.readyState === 'complete') settle();
      }
    }
    // Every measurement follows sync. Keep the path key after dropping so removing a
    // sensitive field cannot revive this visit or release its bins on SPA navigation.
    if (state.visit && (!pages.has(state.visit.path) || /^#!?\//.test(location.hash)
      || heatmapViewport(window.innerWidth) !== state.visit.viewport || !usable())) drop();
    return state.visit;
  };

  host.listen(document, 'click', (event) => {
    const visit = sync();
    // Keyboard and scripted activations have no meaningful position.
    if (!visit || !(event instanceof MouseEvent) || event.button !== 0 || event.detail === 0) return;
    measure(visit);
    const path = event.composedPath().filter((node) => node instanceof Element);
    const target = path[0];
    if (!target || path.some((element) => Element.prototype.matches.call(element, SENSITIVE_ELEMENTS))) return;
    // A closed shadow root hides what was clicked, which could be an input.
    if (target.localName.includes('-') && !target.shadowRoot) return;
    const positions = path.map((element) => getComputedStyle(element).position);
    // Where a stuck element sits on the unscrolled page is unknown: omit it, don't misplace it.
    if (window.scrollY > 0 && positions.includes('sticky')) return;
    const cell = heatmapCell({
      clientX: event.clientX, clientY: event.clientY, scrollX: window.scrollX, scrollY: window.scrollY,
      width: document.documentElement.scrollWidth, height: document.documentElement.scrollHeight,
      pinned: positions.includes('fixed')
    });
    if (cell !== undefined && visit.cells.size < MAX_CELLS) visit.cells.add(cell);
  });
  host.listen(document, 'focusin', () => { if (state.visit && !usable()) drop(); });
  host.listen(window, 'hashchange', sync);
  host.listen(window, 'resize', sync);
  host.listen(window, 'scroll', () => {
    const visit = sync();
    if (visit) measure(visit);
  });
  host.listen(window, 'load', () => { if (sync()) settle(); });
  const finish = () => {
    const visit = sync();
    if (!visit) return;
    measure(visit);
    report();
  };
  host.listen(document, 'visibilitychange', () => { if (document.visibilityState === 'hidden') finish(); });
  host.listen(window, 'pagehide', finish);
  host.onDispose(() => clearTimeout(timer));
  if (sync() && document.readyState === 'complete') settle();
  return { sync, drop };
}
