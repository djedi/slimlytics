import { HEATMAP_EVENT, heatmapOptionsFromScript, startHeatmap, type Heatmap, type HeatmapOptions } from './heatmap';
export { HEATMAP_EVENT, heatmapOptionsFromScript, type HeatmapOptions };

export type Consent = boolean | 'granted' | 'denied';
export type EventProperties = Record<string, string | number | boolean | null>;

export interface TrackerEvent {
  id: string;
  type: 'page' | 'event';
  timestamp: string;
  url: string;
  title?: string;
  referrer?: string;
  name?: string;
  properties?: EventProperties;
  privacyControl?: 'gpc';
}

export interface TrackerPayload {
  sentAt: string;
  events: TrackerEvent[];
}

/** `stillValid` turns false once an opt-out has invalidated the batch; check it before any retry or fallback. */
export type Transport = (url: string, payload: TrackerPayload, stillValid?: () => boolean) => boolean | Promise<boolean>;

export interface TrackerOptions {
  writeKey: string;
  endpoint?: string;
  appendWriteKey?: boolean;
  autoTrack?: boolean;
  batchSize?: number;
  batchInterval?: number;
  respectDnt?: boolean;
  gpcMode?: 'reduce' | 'deny';
  consent?: Consent;
  transport?: Transport;
  /** Page address for hosts without a DOM (React Native). Must not contain personal data. */
  pageUrl?: () => string;
  downloadExtensions?: string[];
  /**
   * Granular interaction tracking, disabled until explicitly enabled.
   */
  autoEvents?: AutoEvents;
  /** Scroll depth percentages (1–100) reported once per page when `autoEvents.scroll` is on. */
  scrollThresholds?: number[];
  /**
   * Core Web Vitals (LCP, INP, CLS), disabled until explicitly enabled. `sampleRate` (0–1,
   * default 1) is the share of page loads that observe and report anything at all.
   */
  webVitals?: boolean | { sampleRate?: number };
  /** Aggregate click and scroll heatmaps, only for the listed public pages. Off by default. */
  heatmap?: HeatmapOptions;
}

export type WebVitalMetric = 'LCP' | 'INP' | 'CLS';
/** Event name used for Core Web Vitals; its properties are only `metric` and `value`. */
export const WEB_VITAL_EVENT = 'web_vital';
const MAX_VITAL_MS = 600_000;
const MAX_INTERACTIONS = 500;

/** Largest layout-shift session window (shifts < 1 s apart, window ≤ 5 s), like CrUX. */
function clsWindow() {
  let worst = 0;
  let current = 0;
  let first = -Infinity;
  let last = -Infinity;
  return (shift: { startTime: number; value: number }) => {
    if (shift.startTime - last < 1_000 && shift.startTime - first < 5_000) {
      current += shift.value;
    } else {
      current = shift.value;
      first = shift.startTime;
    }
    last = shift.startTime;
    worst = Math.max(worst, current);
    return worst;
  };
}

export function computeCls(shifts: ReadonlyArray<{ startTime: number; value: number }>): number {
  const add = clsWindow();
  return shifts.reduce((_, shift) => add(shift), 0);
}

/** INP approximation: the worst interaction, skipping one per 50 interactions (≈ p98). */
export function computeInp(durations: readonly number[], total = durations.length): number | undefined {
  if (durations.length === 0) return undefined;
  const sorted = [...durations].sort((a, b) => b - a);
  // If the requested rank wasn't observed, don't substitute a slower outlier.
  return sorted[Math.floor(Math.max(total, sorted.length) / 50)];
}

/** Web vitals options from `data-web-vitals="true"` and `data-web-vitals-sample="0.25"`. */
export function webVitalsOptionsFromScript(script: HTMLScriptElement | null | undefined): Pick<TrackerOptions, 'webVitals'> {
  if (script?.dataset.webVitals !== 'true') return {};
  const rate = Number(script.dataset.webVitalsSample);
  return { webVitals: { sampleRate: script.dataset.webVitalsSample && rate >= 0 && rate <= 1 ? rate : 1 } };
}

function vitalsSampled(option: TrackerOptions['webVitals']): boolean {
  if (!option) return false;
  const rate = option === true ? 1 : option.sampleRate ?? 1;
  return Number.isFinite(rate) && rate > 0 && Math.random() < Math.min(1, rate);
}

export type AutoEventKey = 'outbound' | 'downloads' | 'forms' | 'scroll' | 'cta' | 'errors' | 'notFound' | 'video';
export type AutoEvents = Partial<Record<AutoEventKey, boolean>>;
export const AUTO_EVENT_KEYS: readonly AutoEventKey[] = ['outbound', 'downloads', 'forms', 'scroll', 'cta', 'errors', 'notFound', 'video'];

const SENSITIVE = /^(token|access_token|auth|authorization|password|passwd|secret|api_?key|email|phone|session|code|signature)$/i;
const DEFAULT_DOWNLOADS = ['pdf', 'zip', 'csv', 'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'dmg', 'exe', 'mp3', 'mp4'];
const DEFAULT_SCROLL_THRESHOLDS = [25, 50, 75, 100];
const VIDEO_MILESTONES = [25, 50, 75];
const MAX_ERRORS_PER_PAGE = 5;
const FORM_REPEAT_MS = 2_000;
/** Longest string any automatic event property may carry. */
const MAX_PROPERTY_LENGTH = 200;
const safeLabel = (value: string) => /^[a-z0-9_-]{1,80}$/i.test(value) ? value : 'unnamed';
export const TRACKER_VERSION = '1.4.0';
export const IGNORE_STORAGE_KEY = 'slimlytics_ignore';
const IGNORE_FRAGMENT = /^#slimlytics-ignore(?:=(on|off|true|false))?$/i;


// Fallback for the current document when the opt-out could not be persisted to localStorage.
let ignoredInMemory: boolean | undefined;
// Incremented on every opt-out, however it is detected. Queues and in-flight batches captured
// under an older generation are dropped, so resuming can never replay pre-opt-out events.
let optOutGeneration = 0;
// When a toggle was last applied, on both clocks an Event.timeStamp may use (page-relative or epoch).
let lastToggleAt = { page: -Infinity, epoch: -Infinity };

/** True when a toggle was applied after `timeStamp`, so an event from then is stale. */
function toggledSince(timeStamp: number): boolean {
  return timeStamp > 1e12 ? timeStamp < lastToggleAt.epoch : timeStamp < lastToggleAt.page;
}

/** True when the site owner opted this browser out with `#slimlytics-ignore`. */
export function isIgnored(): boolean {
  if (ignoredInMemory !== undefined) return ignoredInMemory;
  try {
    return typeof window !== 'undefined' && window.localStorage?.getItem(IGNORE_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

/**
 * Applies a `#slimlytics-ignore` / `#slimlytics-ignore=off` fragment, removes the marker from
 * the address bar, and returns whether this browser is now ignored. `url` defaults to the
 * current location; pass a hashchange event's `newURL` to apply that navigation's fragment.
 */
export function applyIgnoreToggle(url?: string): boolean {
  if (typeof location === 'undefined') return false;
  let hash = location.hash;
  if (url !== undefined) {
    try { hash = new URL(url, location.href).hash; } catch { return isIgnored(); }
  }
  const match = IGNORE_FRAGMENT.exec(hash);
  if (match) {
    const off = /^(off|false)$/i.test(match[1] ?? '');
    if (!off) optOutGeneration += 1;
    lastToggleAt = { page: typeof performance === 'undefined' ? -Infinity : performance.now(), epoch: Date.now() };
    try {
      if (off) window.localStorage.removeItem(IGNORE_STORAGE_KEY);
      else window.localStorage.setItem(IGNORE_STORAGE_KEY, 'true');
      ignoredInMemory = undefined;
    } catch {
      // Storage blocked or full: still honor the choice for this document.
      ignoredInMemory = !off;
    }
    // Only strip the marker if it is still in the address bar.
    if (hash === location.hash) {
      try {
        // Prototype method, not the instance wrapper, so this cleanup is not tracked as a navigation.
        History.prototype.replaceState.call(history, history.state, '', location.pathname + location.search);
      } catch {
        /* non-browser environment */
      }
    }
  }
  return isIgnored();
}

export function redactUrl(value: string): string {
  try {
    const base = typeof location === 'undefined' ? 'https://slimlytics.invalid' : location.href;
    const url = new URL(value, base);
    for (const key of [...url.searchParams.keys()]) {
      if (SENSITIVE.test(key)) url.searchParams.set(key, '[REDACTED]');
    }
    url.hash = '';
    return url.toString();
  } catch {
    return value.split('#')[0].replace(/([?&](?:token|password|email|secret)\s*=)[^&]*/gi, '$1%5BREDACTED%5D');
  }
}

const clip = (value: string, max = MAX_PROPERTY_LENGTH) => value.slice(0, max);

/** Origin and path only: event properties never carry query strings, fragments or non-web URLs. */
function propertyUrl(value: string | null | undefined): string | undefined {
  if (!value) return undefined;
  try {
    const url = new URL(value, typeof document === 'undefined' ? undefined : document.baseURI);
    if (!/^https?:$/.test(url.protocol)) return undefined;
    return clip(`${url.origin}${safePath(url.pathname)}`);
  } catch {
    return undefined;
  }
}

// Never serialize exception text: it can contain arbitrary form values or DOM text.
export function sanitizeErrorMessage(message: unknown): string {
  return typeof message === 'string'
    ? /^(?:Uncaught )?(TypeError|ReferenceError|SyntaxError|RangeError|URIError|EvalError)\b/.exec(message.slice(0, 40))?.[1] ?? 'Error'
    : 'Error';
}

function safePath(path: string): string {
  return path.split('/').some((part) => !/^[a-z0-9._-]{0,32}$/i.test(part)
    || /reset|password|token|invite|verify|auth|secret|magic/i.test(part)) ? '/' : path;
}

function pageUrl(campaigns: boolean): string {
  if (typeof location === 'undefined') return '';
  const url = new URL(location.href);
  if (!/^https?:$/.test(url.protocol)) return '';
  const result = new URL(url.origin);
  // A masked page could evade a site's path exclusions and inflate home-page traffic.
  if (safePath(url.pathname) !== url.pathname || url.pathname.length > 1500) return '';
  result.pathname = url.pathname;
  if (campaigns) {
    for (const key of ['utm_source', 'utm_medium', 'utm_campaign', 'utm_content', 'utm_term']) {
      const value = url.searchParams.get(key);
      if (value && /^[a-z0-9 _.-]{1,80}$/i.test(value)) result.searchParams.set(key, value);
    }
  }
  return result.href;
}

/** Parses `data-auto-events="forms,scroll,-outbound"`; unknown names are ignored. */
export function parseAutoEvents(value: string | null | undefined): AutoEvents {
  const result: AutoEvents = {};
  for (const raw of (value ?? '').split(',')) {
    const token = raw.trim();
    const off = token.startsWith('-');
    const key = (off ? token.slice(1) : token) as AutoEventKey;
    if (AUTO_EVENT_KEYS.includes(key)) result[key] = !off;
  }
  return result;
}

function parseThresholds(value: string): number[] {
  const numbers = value.split(',').map((part) => Number(part.trim()))
    .filter((n) => Number.isInteger(n) && n >= 1 && n <= 100);
  return [...new Set(numbers)].sort((a, b) => a - b);
}

/** Automatic-event options from `data-auto-events` and `data-scroll-thresholds`. */
export function autoEventOptionsFromScript(script: HTMLScriptElement | null | undefined): Pick<TrackerOptions, 'autoEvents' | 'scrollThresholds'> {
  const result: Pick<TrackerOptions, 'autoEvents' | 'scrollThresholds'> = {};
  if (!script) return result;
  if (script.dataset.autoEvents) result.autoEvents = parseAutoEvents(script.dataset.autoEvents);
  if (script.dataset.scrollThresholds) result.scrollThresholds = parseThresholds(script.dataset.scrollThresholds);
  return result;
}

function id(): string {
  if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) return crypto.randomUUID();
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}-${Math.random().toString(36).slice(2)}`;
}

function privacySignals(): { dnt: boolean; gpc: boolean } {
  if (typeof navigator === 'undefined') return { dnt: false, gpc: false };
  const nav = navigator as Navigator & { globalPrivacyControl?: boolean; msDoNotTrack?: string };
  return {
    dnt: nav.doNotTrack === '1' || nav.msDoNotTrack === '1',
    gpc: nav.globalPrivacyControl === true
  };
}

const MAX_QUEUE_SIZE = 100;
const MAX_RETRIES = 3;

export interface FetchTransportOptions {
  /** Extra request headers. Browsers ignore `origin` and may ignore `user-agent`; native apps need both. */
  headers?: Record<string, string>;
  screenWidth?: () => number | undefined;
  /** HTTP status of each request, or undefined when the collector could not be reached. */
  onResult?(status: number | undefined): void;
}

export function fetchTransport(extra: FetchTransportOptions = {}): Transport {
  return (url, payload, stillValid) => sendEvents(extra, url, payload, stillValid);
}

async function sendEvents(extra: FetchTransportOptions, url: string, payload: TrackerPayload, stillValid: () => boolean = () => true): Promise<boolean> {
  const results = await Promise.all(payload.events.map(async (event) => {
    const input = toCollectInput(event);
    const body = JSON.stringify(extra.screenWidth ? { ...input, screenWidth: extra.screenWidth() } : input);
    // Only fetch supports both origin-only referrers and credential omission, including on retry.
    if (!stillValid()) return false;
    if (typeof fetch === 'function') {
      try {
        const response = await fetch(url, {
          method: 'POST',
          headers: { ...extra.headers, 'content-type': 'application/json' },
          body,
          keepalive: true,
          referrerPolicy: 'origin',
          credentials: 'omit'
        });
        extra.onResult?.(response.status);
        if (response.ok) return true;
        // Non-retryable client error (e.g. forbidden origin, invalid payload): drop rather than retry forever.
        if (response.status >= 400 && response.status < 500 && response.status !== 429) return true;
      } catch {
        extra.onResult?.(undefined); // The bounded queue retries.
      }
    }
    applyIgnoreToggle();
    return false;
  }));
  return results.every(Boolean);
}

/** True only in a browser driven by automation (WebDriver, Puppeteer, Playwright). */
function automated(): boolean {
  return typeof navigator !== 'undefined' && navigator.webdriver === true;
}

export interface CollectInput {
  name: string | undefined;
  url: string;
  properties: EventProperties;
  eventId?: string;
  title?: string;
  referrer?: string;
  occurredAt?: string;
  screenWidth?: number;
  privacyControl?: 'gpc';
  trackerVersion?: string;
  webdriver?: true;
}

export function toCollectInput(event: TrackerEvent): CollectInput {
  // Aggregate bins only: no event id, time, title, referrer or screen size.
  if (event.name === HEATMAP_EVENT) return { name: event.name, url: event.url, properties: event.properties ?? {} };
  const referrer = event.referrer?.trim() ? event.referrer : undefined;
  const privacyReduced = event.privacyControl === 'gpc';
  return {
    name: event.type === 'page' ? 'pageview' : event.name,
    ...(event.name === WEB_VITAL_EVENT ? { eventId: event.id } : {}),
    url: event.url,
    title: privacyReduced ? undefined : event.title,
    referrer,
    occurredAt: event.timestamp,
    properties: privacyReduced ? {} : event.properties ?? {},
    screenWidth: typeof screen === 'undefined' ? undefined : screen.width,
    privacyControl: event.privacyControl,
    trackerVersion: TRACKER_VERSION,
    // Sent only when true; the collector records the event as automated traffic, not the flag.
    ...(automated() ? { webdriver: true as const } : {})
  };
}

export function collectorUrl(endpoint: string, writeKey: string, appendWriteKey = true): string {
  if (!appendWriteKey) return endpoint;
  if (endpoint.includes('{writeKey}')) return endpoint.replace('{writeKey}', encodeURIComponent(writeKey));
  return `${endpoint.replace(/\/$/, '')}/${encodeURIComponent(writeKey)}`;
}

export interface Tracker {
  page(properties?: EventProperties): string | undefined;
  event(name: string, properties?: EventProperties): string | undefined;
  /** Records a `404` event for the current page (once per page) when `autoEvents.notFound` is on. */
  notFound(): string | undefined;
  /** Reconcile privacy changes before router deduplication. */
  syncPrivacy(): void;
  consent(value: Consent): void;
  flush(): Promise<boolean>;
  destroy(): void;
}

interface VitalsScope {
  cleanup: Array<() => void>;
  stop?(): void;
  sync(): boolean;
  flush(): Promise<boolean>;
}

interface Delivery {
  vitals?: VitalsScope;
  sending?: Promise<boolean>;
  failures: number;
  epoch: number;
  enabled(): boolean;
  finish(events: TrackerEvent[], ok: boolean, valid: () => boolean): void;
}
// A request already in progress must settle against the latest compatible queue.
const pending = new WeakMap<Tracker, (target: string, options: TrackerOptions) => { items: TrackerEvent[]; delivery: Delivery } | undefined>();

export function createTracker(options: TrackerOptions, handoff?: { previous?: Tracker; accepted?(): void; discarded(ids: string[]): void }): Tracker {
  const discarded = handoff?.discarded;
  if (!options.writeKey?.trim()) throw new Error('Slimlytics: writeKey is required');
  const endpoint = collectorUrl(options.endpoint ?? '/api/collect', options.writeKey, options.appendWriteKey);
  const transport = options.transport ?? fetchTransport();
  const queue: TrackerEvent[] = [];
  const queuedIds = new Set<string>();
  const disposers: Array<() => void> = [];
  const batchSize = Math.max(1, options.batchSize ?? 10);
  const batchInterval = Math.max(50, options.batchInterval ?? 5_000);

  let allowed = options.consent !== false && options.consent !== 'denied';
  let destroyed = false;
  let timer: number | undefined;
  let heatmap: Heatmap | undefined;

  const clearTimer = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  };
  const scheduleFlush = (delay = batchInterval) => {
    if (destroyed || typeof window === 'undefined' || timer !== undefined || queue.length === 0) return;
    timer = window.setTimeout(() => {
      timer = undefined;
      void flush();
    }, delay);
  };

  const signals = () => privacySignals();
  const enabled = () => {
    const privacy = signals();
    return !destroyed
      && allowed
      && !isIgnored()
      && !(options.respectDnt !== false && privacy.dnt)
      && !(options.gpcMode === 'deny' && privacy.gpc);
  };
  // Drop anything retained from before an opt-out so resuming later cannot replay it.
  let queueGeneration = optOutGeneration;
  const discardQueue = () => {
    discarded?.(queue.filter(item => item.type === 'page').map(item => item.id));
    queue.length = 0;
    queuedIds.clear();
    clearTimer();
  };
  const discardIfIgnored = (force = false) => {
    if (force || isIgnored()) optOutGeneration += 1;
    if (queueGeneration === optOutGeneration) return false;
    delivery.vitals?.stop?.();
    heatmap?.drop();
    queueGeneration = optOutGeneration;
    discardQueue();
    return true;
  };
  const enqueue = (event: TrackerEvent): string | undefined => {
    // Pick up fragments set via History API navigation, which fires no hashchange (e.g. autoTrack: false).
    if (typeof window !== 'undefined') applyIgnoreToggle();
    discardIfIgnored();
    if (!enabled() || !event.url || event.url.length > 2048 || queuedIds.has(event.id)) return undefined;
    if (queue.length >= MAX_QUEUE_SIZE) {
      const dropped = queue.shift();
      if (dropped) queuedIds.delete(dropped.id);
    }
    queuedIds.add(event.id);
    if (event.privacyControl === 'gpc') event.properties = {};
    queue.push(event);
    if (queue.length >= batchSize) void flush();
    else scheduleFlush();
    return event.id;
  };
  const context = (campaigns = false) => ({
    timestamp: new Date().toISOString(),
    url: options.pageUrl ? options.pageUrl() : pageUrl(campaigns && !signals().gpc),
    privacyControl: signals().gpc ? 'gpc' as const : undefined
  });

  const event = (name: string, properties?: EventProperties) => {
    if (!name?.trim()) throw new Error('Slimlytics: event name is required');
    return enqueue({ id: id(), type: 'event', ...context(), name: name.slice(0, 120), properties });
  };

  const on = (key: AutoEventKey) => options.autoEvents?.[key] === true;
  // Named form controls can shadow even DOM methods on forms (including CTA ancestors).
  const closest = (element: Element, selector: string) => Element.prototype.closest.call(element, selector);
  const attribute = (element: Element, key: string) => Element.prototype.getAttribute.call(element, key);
  const ignored = (element: Element) => closest(element, '[data-slimlytics-ignore]') !== null;
  const documentIgnored = () => typeof document !== 'undefined' && ignored(document.body ?? document.documentElement);
  // Per-page dedupe state, reset whenever the (redacted, fragment-free) URL changes, so SPA
  // navigations start fresh while repeated signals on one page are reported once.
  let pageState = { key: '', scroll: new Set<number>(), errors: new Set<string>(), notFound: false };
  const currentPage = () => {
    const key = typeof location === 'undefined' ? '' : redactUrl(location.href);
    if (key !== pageState.key) pageState = { key, scroll: new Set(), errors: new Set(), notFound: false };
    return pageState;
  };
  const notFound = () => {
    if (!on('notFound') || typeof location === 'undefined' || documentIgnored()) return undefined;
    const state = currentPage();
    if (state.notFound) return undefined;
    const sent = event('404', { path: clip(safePath(location.pathname)) });
    if (sent) state.notFound = true;
    return sent;
  };
  const detectNotFound = (changes?: MutationRecord[]) => {
    if (typeof document === 'undefined') return;
    const meta = document.querySelector('meta[name="slimlytics-status"]');
    if (meta?.getAttribute('content')?.trim() !== '404') return;
    // Unrelated head changes (e.g. title) do not confirm the old marker for a new route.
    if (!changes || changes.some(change => change.target === meta || Array.from(change.addedNodes).includes(meta))) notFound();
  };

  let initialPageTime: string | undefined;
  const recordPage = (properties?: EventProperties) => {
    const pageContext = context(true);
    initialPageTime ??= pageContext.timestamp;
    const sent = enqueue({
      id: id(), type: 'page', ...pageContext,
      referrer: typeof document === 'undefined' || !document.referrer ? undefined : propertyUrl(document.referrer),
      properties
    });
    currentPage();
    heatmap?.sync();
    return sent;
  };
  const page = (properties?: EventProperties) => {
    const sent = recordPage(properties);
    if (on('notFound')) detectNotFound();
    return sent;
  };
  const finish: Delivery['finish'] = (events, ok, valid) => {
    if (ok || discardIfIgnored() || !valid() || ++delivery.failures > MAX_RETRIES) {
      delivery.failures = 0;
      events.forEach(item => queuedIds.delete(item.id));
      scheduleFlush();
      return;
    }
    queue.unshift(...events);
    events.forEach(item => queuedIds.add(item.id));
    queue.splice(MAX_QUEUE_SIZE).forEach(item => queuedIds.delete(item.id));
    scheduleFlush(batchInterval * Math.min(8, 2 ** (delivery.failures - 1)));
  };
  let delivery: Delivery = { failures: 0, epoch: 0, enabled, finish };
  const flush = async (): Promise<boolean> => {
    // Before the in-flight early return, so a pending opt-out invalidates the batch being sent.
    if (typeof window !== 'undefined') applyIgnoreToggle();
    discardIfIgnored();
    if (delivery.sending) return delivery.sending;
    clearTimer();
    if (!enabled() || queue.length === 0) return false;
    const events = queue.splice(0, batchSize);
    const epoch = optOutGeneration;
    const owner = delivery;
    const consentAtSend = owner.epoch;
    const valid = () => epoch === optOutGeneration && consentAtSend === owner.epoch && owner.enabled();
    owner.sending = Promise.resolve(transport(endpoint, { sentAt: new Date().toISOString(), events }, valid))
      .catch(() => false)
      .then((ok) => {
        owner.finish(events, ok, valid);
        return ok;
      })
      .finally(() => { owner.sending = undefined; });
    return owner.sending;
  };

  // Process opt-out fragments even without auto-tracking so manual page()/event() calls respect them.
  // React Native defines `window` without a document or global event listeners.
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    applyIgnoreToggle();
    // Same-document navigation to the fragment (in-page link, address bar edit) does not re-run init.
    // hashchange is async: location.hash may already be past this event's fragment, so read newURL.
    const onHashChange = (change: HashChangeEvent) => {
      // Skip if a newer choice was already applied (e.g. by page()/flush() after a later pushState).
      if (!toggledSince(change.timeStamp)) applyIgnoreToggle(change.newURL || undefined);
      discardIfIgnored();
    };
    // Another tab on this origin opted out: drop this tab's queue now.
    const onStorage = (change: StorageEvent) => {
      // Use the event's value: the other tab may have resumed again before this event is handled.
      if (change.key === IGNORE_STORAGE_KEY) discardIfIgnored(change.newValue === 'true');
    };
    addEventListener('hashchange', onHashChange);
    addEventListener('storage', onStorage);
    disposers.push(() => {
      removeEventListener('hashchange', onHashChange);
      removeEventListener('storage', onStorage);
    });
  }
  if (on('notFound') && typeof document !== 'undefined') {
    if (options.autoTrack === false) detectNotFound();
    // History may change long before the destination renders. Trust only fresh status writes.
    if (document.head && typeof MutationObserver !== 'undefined') {
      const observer = new MutationObserver(detectNotFound);
      observer.observe(document.head, { childList: true, subtree: true, attributeFilter: ['name', 'content'] });
      disposers.push(() => observer.disconnect());
    }
  }
  if (options.autoTrack !== false && typeof window !== 'undefined') {
    let observedUrl = redactUrl(location.href);
    let recorded = Boolean(page());
    // Send the first pageview promptly so short visits are not lost waiting on the batch timer.
    void flush();
    const originalPush = history.pushState;
    const originalReplace = history.replaceState;
    // Even a rejected route separates visits. Retry it if consent changes before a repeat push.
    const trackNavigation = () => queueMicrotask(() => {
      applyIgnoreToggle();
      const nextUrl = redactUrl(location.href);
      if (nextUrl === observedUrl && recorded) return;
      observedUrl = nextUrl;
      recorded = Boolean(recordPage());
    });
    const onPopState = () => trackNavigation();
    history.pushState = function (...args) { originalPush.apply(this, args); trackNavigation(); };
    history.replaceState = function (...args) { originalReplace.apply(this, args); trackNavigation(); };
    addEventListener('popstate', onPopState);
    disposers.push(() => {
      history.pushState = originalPush;
      history.replaceState = originalReplace;
      removeEventListener('popstate', onPopState);
    });
  }

  if (handoff?.previous && enabled()) {
    const prior = pending.get(handoff.previous)?.(endpoint, options);
    if (prior) {
      delivery = Object.assign(prior.delivery, { enabled, finish });
      if (delivery.vitals) Object.assign(delivery.vitals, { sync: discardIfIgnored, flush });
      handoff.accepted?.();
      prior.items.forEach(enqueue);
      scheduleFlush();
    }
  }

  // Automatic events. Listeners are attached once per tracker (never per navigation) and read
  // only URLs, attributes the site author sets for analytics, and numeric positions: never form
  // values, DOM text, query strings or fragments.
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    const listen = (target: EventTarget, type: string, handler: (event: Event) => void, capture = true, cleanup = disposers) => {
      target.addEventListener(type, handler, { capture, passive: true });
      cleanup.push(() => target.removeEventListener(type, handler, capture));
    };


    if (on('outbound') || on('downloads') || on('cta')) {
      listen(document, 'click', (click) => {
        if (!(click.target instanceof Element) || ignored(click.target)) return;
        const cta = on('cta') ? closest(click.target, '[data-slimlytics-cta]') : null;
        if (cta && !ignored(cta)) {
          event('cta_click', {
            cta: safeLabel(attribute(cta, 'data-slimlytics-cta')?.trim() ?? ''),
            element: cta instanceof HTMLFormElement ? 'form' : clip(cta.tagName.toLowerCase(), 32)
          });
        }
        const anchor = closest(click.target, 'a[href]');
        if (!anchor || ignored(anchor)) return;
        let url: URL;
        try { url = new URL(anchor.getAttribute('href') ?? '', document.baseURI); } catch { return; }
        if (!/^https?:$/.test(url.protocol)) return;
        const extension = url.pathname.split('/').pop()?.split('.').slice(1).pop()?.toLowerCase();
        const href = propertyUrl(url.href);
        if (!href) return;
        if (on('downloads') && extension && (options.downloadExtensions ?? DEFAULT_DOWNLOADS).includes(extension)) {
          event('download', { url: href, extension: clip(extension, 16) });
        } else if (url.origin !== location.origin && on('outbound')) {
          event('outbound', { url: href });
        }
      });
    }

    if (on('forms')) {
      const lastSubmit = new WeakMap<HTMLFormElement, number>();
      listen(document, 'submit', (submit) => {
        const form = submit.target;
        if (!(form instanceof HTMLFormElement) || ignored(form)) return;
        const submitter = (submit as SubmitEvent).submitter;
        if (submitter && ignored(submitter)) return;
        const effective = (key: 'method' | 'action') =>
          (submitter ? attribute(submitter, `form${key}`) : null) ?? attribute(form, key);
        const now = Date.now();
        if (now - (lastSubmit.get(form) ?? -Infinity) < FORM_REPEAT_MS) return;

        const label = (attribute(form, 'id') || attribute(form, 'name') || '').trim();
        const method = (effective('method') ?? 'get').toLowerCase();
        const properties: EventProperties = {
          method: ['get', 'post', 'dialog'].includes(method) ? method : 'get'
        };
        if (label) properties.form = safeLabel(label);
        const action = propertyUrl(effective('action') || location.href);
        if (action) properties.action = action;
        if (event('form_submit', properties)) lastSubmit.set(form, now);
      });
    }

    if (on('scroll')) {
      const thresholds = (options.scrollThresholds ?? DEFAULT_SCROLL_THRESHOLDS)
        .filter((n) => Number.isInteger(n) && n > 0 && n <= 100)
        .sort((a, b) => a - b);
      listen(window, 'scroll', () => {
        if (documentIgnored()) return;
        const height = document.documentElement.scrollHeight;
        if (!height) return;
        const depth = Math.min(100, ((window.scrollY + window.innerHeight) / height) * 100);
        const state = currentPage();
        for (const threshold of thresholds) {
          if (depth + 0.5 < threshold || state.scroll.has(threshold)) continue;
          if (event('scroll_depth', { depth: threshold })) state.scroll.add(threshold);
        }
      }, false);
    }

    if (on('errors')) {
      const report = (properties: EventProperties) => {
        if (documentIgnored()) return;
        const state = currentPage();
        const signature = `${properties.kind}|${properties.message}|${properties.source ?? ''}|${properties.line ?? ''}`;
        if (state.errors.size >= MAX_ERRORS_PER_PAGE || state.errors.has(signature)) return;
        if (event('js_error', properties)) state.errors.add(signature);
      };
      listen(window, 'error', (error) => {
        if (!(error instanceof ErrorEvent)) return;
        const properties: EventProperties = {
          kind: 'error',
          message: sanitizeErrorMessage(error.message)
        };
        const source = propertyUrl(error.filename);
        if (source) properties.source = source;
        if (error.lineno > 0) properties.line = error.lineno;
        if (error.colno > 0) properties.column = error.colno;
        report(properties);
      }, false);
      listen(window, 'unhandledrejection', (rejection) => {
        const reason = (rejection as PromiseRejectionEvent).reason;
        const message = reason instanceof Error ? reason.name : typeof reason === 'string' ? reason : '';
        report({ kind: 'unhandledrejection', message: sanitizeErrorMessage(message) });
      }, false);
    }

    if (on('video')) {
      const videos = new WeakMap<HTMLVideoElement, { src?: string; played: boolean; milestones: Set<number>; complete: boolean }>();
      const details = (video: HTMLVideoElement): EventProperties => {
        const properties: EventProperties = {};
        const src = propertyUrl(video.currentSrc || video.getAttribute('src'));
        if (src) properties.src = src;
        if (Number.isFinite(video.duration) && video.duration > 0) properties.duration = Math.round(video.duration);
        return properties;
      };
      const onMedia = (media: Event) => {
        const video = media.target;
        if (!(video instanceof HTMLVideoElement) || ignored(video)) return;
        let state = videos.get(video);
        // Local identity only: distinct streams may share a sanitized URL. Only details() serializes it.
        const src = video.currentSrc || video.src;
        if (!state || state.src !== src) {
          state = { src, played: false, milestones: new Set(), complete: false };
          videos.set(video, state);
        }
        if (media.type === 'play' && !state.played) {
          if (event('video', { action: 'play', ...details(video) })) state.played = true;
        } else if (media.type === 'timeupdate' && video.duration > 0 && Number.isFinite(video.duration)) {
          const progress = (video.currentTime / video.duration) * 100;
          for (const milestone of VIDEO_MILESTONES) {
            if (progress < milestone || state.milestones.has(milestone)) continue;
            if (event('video', { action: 'progress', progress: milestone, ...details(video) })) state.milestones.add(milestone);
          }
        } else if (media.type === 'ended' && !state.complete) {
          if (event('video', { action: 'complete', ...details(video) })) state.complete = true;
        }
      };
      for (const type of ['play', 'timeupdate', 'ended']) listen(document, type, onMedia);
    }

    const heatmapAllowed = () => {
      applyIgnoreToggle();
      discardIfIgnored();
      const privacy = signals();
      return enabled() && !privacy.dnt && !privacy.gpc && !automated() && !documentIgnored();
    };
    heatmap = startHeatmap(options.heatmap, {
      key: endpoint,
      allowed: heatmapAllowed,
      listen,
      onDispose: (dispose) => disposers.push(dispose),
      // Sent once and never queued: a lost sample is harmless, a repeated one would count twice.
      send: (path, properties) => {
        const report: TrackerEvent = {
          id: id(), type: 'event', timestamp: new Date().toISOString(),
          url: location.origin + path, name: HEATMAP_EVENT, properties
        };
        void (async () => transport(endpoint, { sentAt: report.timestamp, events: [report] }, heatmapAllowed))().catch(() => false);
      }
    });

    // Core Web Vitals: sampled once per tracker, observed passively and reported once, when the
    // page is first hidden. Values only: no element selectors, URLs or attribution details.
    // Keep sampling, observers and retry timers with the document, not the interaction listeners.
    const owner = delivery;
    const inherited = owner.vitals;
    const scope: VitalsScope = owner.vitals ??= { cleanup: [], sync: discardIfIgnored, flush };
    if (!inherited && vitalsSampled(options.webVitals) && typeof PerformanceObserver !== 'undefined' && enabled() && !signals().gpc && !documentIgnored()) {
      const supported = (PerformanceObserver as { supportedEntryTypes?: readonly string[] }).supportedEntryTypes ?? [];
      const landing = pageUrl(false);
      const timestamp = initialPageTime ?? new Date().toISOString();
      const observers: PerformanceObserver[] = [];
      const drains: Array<() => void> = [];
      const addShift = clsWindow();
      let cls = 0;
      const interactions = new Map<number, number>();

      // Async initialization can follow a tab switch. Require evidence of a foreground
      // navigation and accept buffered paints only before the first hide.
      let firstHidden = 0;
      try {
        const states = performance.getEntriesByType('visibility-state');
        if (states[0]?.name === 'visible' && states[0].startTime === 0) {
          firstHidden = states.find((state) => state.name === 'hidden')?.startTime ?? Infinity;
        }
      } catch { /* No visibility history: omit LCP, not the other metrics. */ }
      let lcpOpen = firstHidden > 0 && document.visibilityState === 'visible';
      let lcp: number | undefined;
      let reported = false;
      const observe = (type: string, handle: (entry: PerformanceEntry & Record<string, unknown>) => void, extra: Record<string, unknown> = {}) => {
        if (!supported.includes(type)) return false;
        try {
          const observer = new PerformanceObserver((list) => {
            for (const entry of list.getEntries()) handle(entry as PerformanceEntry & Record<string, unknown>);
          });
          observer.observe({ type, buffered: true, ...extra } as PerformanceObserverInit);
          observers.push(observer);
          drains.push(() => {
            for (const entry of observer.takeRecords()) handle(entry as PerformanceEntry & Record<string, unknown>);
          });
          return true;
        } catch {
          /* unsupported options in this browser: skip the metric */
          return false;
        }
      };
      const stop = () => {
        reported = true;
        drains.length = 0;
        interactions.clear();
        observers.splice(0).forEach((observer) => observer.disconnect());
      };
      scope.stop = stop;
      scope.cleanup.push(stop);
      if (lcpOpen) observe('largest-contentful-paint', (entry) => {
        if (lcpOpen && entry.startTime < firstHidden) lcp = entry.startTime;
      });
      const clsObserved = observe('layout-shift', (entry) => {
        if (!entry.hadRecentInput && typeof entry.value === 'number') cls = addShift({ startTime: entry.startTime, value: entry.value });
      });
      const onInteraction = (entry: PerformanceEntry & Record<string, unknown>) => {
        const key = Number(entry.interactionId);
        if (!(key > 0)) return;

        if (!interactions.has(key) && interactions.size >= MAX_INTERACTIONS) {
          let fastest = key;
          let shortest = entry.duration;
          for (const [id, duration] of interactions) {
            if (duration < shortest) { fastest = id; shortest = duration; }
          }
          if (fastest === key) return;
          interactions.delete(fastest);
        }
        interactions.set(key, Math.max(interactions.get(key) ?? 0, entry.duration));
      };
      observe('event', onInteraction, { durationThreshold: 16 });
      observe('first-input', onInteraction);
      const closeLcp = () => {
        if (lcpOpen) drains.forEach((drain) => drain());
        lcpOpen = false;
      };
      for (const type of ['keydown', 'pointerdown']) listen(window, type, closeLcp, true, scope.cleanup);

      const report = () => {
        applyIgnoreToggle();
        scope.sync();
        if (reported) return;
        drains.forEach((drain) => drain());
        // ID gaps cannot reveal fast interactions after the last observed entry.
        const total = (performance as Performance & { interactionCount?: number }).interactionCount;
        const inp = total && Number.isSafeInteger(total) && total > 0
          ? computeInp([...interactions.values()], total) : undefined;
        const values: Array<[WebVitalMetric, number | undefined]> = [
          ['LCP', lcp === undefined ? undefined : Math.round(lcp)],
          ['INP', inp === undefined ? undefined : Math.round(inp)],
          ['CLS', clsObserved ? Math.round(cls * 10_000) / 10_000 : undefined]
        ];
        stop();
        // GPC strips event properties, so vitals would be empty; ignored documents opt out.
        if (!landing || landing.length > 2048) return;
        const epoch = optOutGeneration;
        const consentAtSend = owner.epoch;
        const valid = () => owner.vitals === scope && epoch === optOutGeneration && consentAtSend === owner.epoch
          && owner.enabled() && !signals().gpc && !documentIgnored();
        if (!valid()) return;
        const events: TrackerEvent[] = [];
        for (const [metric, value] of values) {
          if (value === undefined || !Number.isFinite(value) || value < 0 || value > (metric === 'CLS' ? 100 : MAX_VITAL_MS)) continue;
          events.push({ id: id(), type: 'event', timestamp, url: landing, name: WEB_VITAL_EVENT, properties: { metric, value } });
        }
        if (!events.length) return;
        // Start keepalive requests synchronously, even if a pageview is still in flight.
        // Each collector POST succeeds independently. Keep retries separate from the
        // ordinary queue so they retain the original consent epoch and stricter GPC gate.
        const deliver = async (event: TrackerEvent, attempt = 0) => {
          applyIgnoreToggle();
          if (!valid()) return;
          try {
            if (await transport(endpoint, { sentAt: new Date().toISOString(), events: [event] }, valid)) return;
          } catch { /* same retry policy as a failed response */ }
          if (attempt >= MAX_RETRIES || !valid()) return;
          const timer = window.setTimeout(() => void deliver(event, attempt + 1), batchInterval * 2 ** attempt);
          scope.cleanup.push(() => window.clearTimeout(timer));
        };
        for (const event of events) void deliver(event);
      };
      listen(document, 'visibilitychange', () => { if (document.visibilityState === 'hidden') report(); }, true, scope.cleanup);
      listen(window, 'pagehide', () => { report(); void scope.flush(); }, true, scope.cleanup);
    }
  }

  const onHidden = () => { if (document.visibilityState === 'hidden') void flush(); };
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', onHidden);
    disposers.push(() => document.removeEventListener('visibilitychange', onHidden));
  }

  const instance: Tracker = {
    page,
    event,
    notFound,
    syncPrivacy() { discardIfIgnored(); },
    consent(value) {
      allowed = value === true || value === 'granted';
      if (!allowed) { delivery.vitals?.stop?.(); heatmap?.drop(); delivery.epoch += 1; discardQueue(); }
      else heatmap?.sync();
    },
    async flush() {
      // An explicit router flush also covers events queued behind a successful request.
      const waiting = discarded !== undefined && delivery.sending && queue.length > 0;
      const ok = await flush();
      return waiting && ok && queue.length > 0 ? flush() : ok;
    },
    destroy() {
      if (destroyed) return;
      void flush();
      destroyed = true;
      clearTimer();
      delivery.vitals?.cleanup.splice(0).forEach(dispose => dispose());
      disposers.splice(0).forEach((dispose) => dispose());
    }
  };
  pending.set(instance, (target, next) => {
    if (target !== endpoint || next.writeKey !== options.writeKey || next.transport !== options.transport
      || discardIfIgnored() || !enabled()) return undefined;
    const items = queue.splice(0);
    items.forEach(item => queuedIds.delete(item.id));
    if (JSON.stringify(next.webVitals) !== JSON.stringify(options.webVitals)) {
      delivery.vitals?.cleanup.splice(0).forEach(dispose => dispose());
      delivery.vitals = undefined;
    }
    const prior = { items, delivery };
    delivery = { failures: 0, epoch: 0, enabled, finish };
    return prior;
  });
  return instance;
}

let singleton: Tracker | undefined;
export function init(options: TrackerOptions): Tracker {
  singleton?.destroy();
  singleton = createTracker(options);
  return singleton;
}
export const page = (properties?: EventProperties) => singleton?.page(properties);
export const event = (name: string, properties?: EventProperties) => singleton?.event(name, properties);
export const consent = (value: Consent) => singleton?.consent(value);
export const notFound = () => singleton?.notFound();

export function trackerOptionsFromScript(script: HTMLScriptElement | null): TrackerOptions | undefined {
  const writeKey = script?.dataset.writeKey?.trim();
  if (!script || !writeKey) return undefined;
  return {
    writeKey,
    endpoint: script.dataset.endpoint || '/api/collect',
    autoTrack: script.dataset.autoTrack !== 'false',
    respectDnt: script.dataset.respectDnt !== 'false',
    gpcMode: script.dataset.gpcMode === 'deny' ? 'deny' : 'reduce',
    consent: script.dataset.consent === 'denied' ? 'denied' : 'granted',
    ...autoEventOptionsFromScript(script),
    ...webVitalsOptionsFromScript(script),
    ...heatmapOptionsFromScript(script)
  };
}

if (typeof window !== 'undefined' && typeof document !== 'undefined') {
  (window as typeof window & { Slimlytics?: unknown }).Slimlytics = {
    init, page, event, consent, notFound, createTracker, isIgnored, autoEventOptionsFromScript, webVitalsOptionsFromScript,
    heatmapOptionsFromScript
  };
  const options = trackerOptionsFromScript(document.currentScript as HTMLScriptElement | null);
  if (options) init(options);
}
