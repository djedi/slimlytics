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
  downloadExtensions?: string[];
}

const SENSITIVE = /^(token|access_token|auth|authorization|password|passwd|secret|api_?key|email|phone|session|code|signature)$/i;
const DEFAULT_DOWNLOADS = ['pdf', 'zip', 'csv', 'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'dmg', 'exe', 'mp3', 'mp4'];
export const TRACKER_VERSION = '1.2.0';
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

async function defaultTransport(url: string, payload: TrackerPayload, stillValid: () => boolean = () => true): Promise<boolean> {
  const results = await Promise.all(payload.events.map(async (event) => {
    const body = JSON.stringify(toCollectInput(event));
    // Prefer fetch with keepalive: Safari sendBeacon has historically dropped or mishandled
    // application/json Content-Type while still returning true.
    if (typeof fetch === 'function') {
      try {
        const response = await fetch(url, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body,
          keepalive: true,
          credentials: 'omit'
        });
        if (response.ok) return true;
        // Non-retryable client error (e.g. forbidden origin, invalid payload): drop rather than retry forever.
        if (response.status >= 400 && response.status < 500 && response.status !== 429) return true;
      } catch {
        /* fall through to sendBeacon */
      }
    }
    // The browser may have opted out (and possibly resumed) while the fetch was pending.
    if (applyIgnoreToggle() || !stillValid()) return false;
    if (typeof navigator !== 'undefined' && typeof navigator.sendBeacon === 'function') {
      try {
        return navigator.sendBeacon(url, new Blob([body], { type: 'application/json' }));
      } catch {
        return false;
      }
    }
    return false;
  }));
  return results.every(Boolean);
}

/** True only in a browser driven by automation (WebDriver, Puppeteer, Playwright). */
function automated(): boolean {
  return typeof navigator !== 'undefined' && navigator.webdriver === true;
}

export function toCollectInput(event: TrackerEvent) {
  const referrer = event.referrer?.trim() ? event.referrer : undefined;
  const privacyReduced = event.privacyControl === 'gpc';
  return {
    name: event.type === 'page' ? 'pageview' : event.name,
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

function collectorUrl(endpoint: string, writeKey: string, appendWriteKey = true): string {
  if (!appendWriteKey) return endpoint;
  if (endpoint.includes('{writeKey}')) return endpoint.replace('{writeKey}', encodeURIComponent(writeKey));
  return `${endpoint.replace(/\/$/, '')}/${encodeURIComponent(writeKey)}`;
}

export interface Tracker {
  page(properties?: EventProperties): string | undefined;
  event(name: string, properties?: EventProperties): string | undefined;
  consent(value: Consent): void;
  flush(): Promise<boolean>;
  destroy(): void;
}

export function createTracker(options: TrackerOptions): Tracker {
  if (!options.writeKey?.trim()) throw new Error('Slimlytics: writeKey is required');
  const endpoint = collectorUrl(options.endpoint ?? '/api/collect', options.writeKey, options.appendWriteKey);
  const transport = options.transport ?? defaultTransport;
  const queue: TrackerEvent[] = [];
  const queuedIds = new Set<string>();
  const disposers: Array<() => void> = [];
  const batchSize = Math.max(1, options.batchSize ?? 10);
  const batchInterval = Math.max(50, options.batchInterval ?? 5_000);
  let allowed = options.consent !== false && options.consent !== 'denied';
  let destroyed = false;
  let sending: Promise<boolean> | undefined;
  let timer: number | undefined;
  let consecutiveFailures = 0;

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
  const discardIfIgnored = (force = false) => {
    if (force || isIgnored()) optOutGeneration += 1;
    if (queueGeneration === optOutGeneration) return false;
    queueGeneration = optOutGeneration;
    queue.length = 0;
    queuedIds.clear();
    clearTimer();
    return true;
  };
  const enqueue = (event: TrackerEvent): string | undefined => {
    // Pick up fragments set via History API navigation, which fires no hashchange (e.g. autoTrack: false).
    if (typeof window !== 'undefined') applyIgnoreToggle();
    discardIfIgnored();
    if (!enabled() || queuedIds.has(event.id)) return undefined;
    if (queue.length >= MAX_QUEUE_SIZE) {
      const dropped = queue.shift();
      if (dropped) queuedIds.delete(dropped.id);
    }
    queuedIds.add(event.id);
    queue.push(event);
    if (queue.length >= batchSize) void flush();
    else scheduleFlush();
    return event.id;
  };
  const context = () => ({
    timestamp: new Date().toISOString(),
    url: redactUrl(typeof location === 'undefined' ? '' : location.href),
    privacyControl: signals().gpc ? 'gpc' as const : undefined
  });

  const page = (properties?: EventProperties) => enqueue({
    id: id(), type: 'page', ...context(),
    title: typeof document === 'undefined' ? undefined : document.title.slice(0, 500),
    referrer: typeof document === 'undefined' || !document.referrer ? undefined : redactUrl(document.referrer),
    properties
  });
  const event = (name: string, properties?: EventProperties) => {
    if (!name?.trim()) throw new Error('Slimlytics: event name is required');
    return enqueue({ id: id(), type: 'event', ...context(), name: name.slice(0, 120), properties });
  };
  const flush = async (): Promise<boolean> => {
    // Before the in-flight early return, so a pending opt-out invalidates the batch being sent.
    if (typeof window !== 'undefined') applyIgnoreToggle();
    discardIfIgnored();
    if (sending) return sending;
    clearTimer();
    if (!enabled() || queue.length === 0) return false;
    const events = queue.splice(0, batchSize);
    const epoch = optOutGeneration;
    const requeue = () => {
      consecutiveFailures += 1;
      if (discardIfIgnored() || epoch !== optOutGeneration || consecutiveFailures > MAX_RETRIES) {
        events.forEach((item) => queuedIds.delete(item.id));
        if (consecutiveFailures > MAX_RETRIES) consecutiveFailures = 0;
      } else {
        queue.unshift(...events);
        if (queue.length > MAX_QUEUE_SIZE) {
          queue.splice(MAX_QUEUE_SIZE).forEach((item) => queuedIds.delete(item.id));
        }
        scheduleFlush(batchInterval * Math.min(8, 2 ** (consecutiveFailures - 1)));
      }
    };
    sending = Promise.resolve(transport(endpoint, { sentAt: new Date().toISOString(), events }, () => epoch === optOutGeneration))
      .then((ok) => {
        if (ok) {
          consecutiveFailures = 0;
          events.forEach((item) => queuedIds.delete(item.id));
          if (queue.length > 0) scheduleFlush();
        } else {
          requeue();
        }
        return ok;
      })
      .catch(() => { requeue(); return false; })
      .finally(() => { sending = undefined; });
    return sending;
  };

  // Process opt-out fragments even without auto-tracking so manual page()/event() calls respect them.
  if (typeof window !== 'undefined') {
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
  if (options.autoTrack !== false && typeof window !== 'undefined') {
    let lastTrackedUrl = redactUrl(location.href);
    page();
    // Send the first pageview promptly so short visits are not lost waiting on the batch timer.
    void flush();
    const originalPush = history.pushState;
    const originalReplace = history.replaceState;
    const trackNavigation = (dedupe = false) => queueMicrotask(() => {
      applyIgnoreToggle();
      const nextUrl = redactUrl(location.href);
      if (dedupe && nextUrl === lastTrackedUrl) return;
      lastTrackedUrl = nextUrl;
      page();
    });
    const onPopState = () => trackNavigation(false);
    history.pushState = function (...args) { originalPush.apply(this, args); trackNavigation(false); };
    history.replaceState = function (...args) { originalReplace.apply(this, args); trackNavigation(true); };
    addEventListener('popstate', onPopState);
    disposers.push(() => {
      history.pushState = originalPush;
      history.replaceState = originalReplace;
      removeEventListener('popstate', onPopState);
    });

    const onClick = (click: MouseEvent) => {
      const target = click.target instanceof Element ? click.target.closest('a[href]') as HTMLAnchorElement | null : null;
      if (!target || target.hasAttribute('data-slimlytics-ignore')) return;
      let url: URL;
      try { url = new URL(target.href, location.href); } catch { return; }
      const extension = url.pathname.split('.').pop()?.toLowerCase();
      if (extension && (options.downloadExtensions ?? DEFAULT_DOWNLOADS).includes(extension)) {
        event('download', { url: redactUrl(url.href), label: (target.textContent ?? '').trim().slice(0, 120) });
      } else if (/^https?:$/.test(url.protocol) && url.origin !== location.origin) {
        event('outbound', { url: redactUrl(url.href), label: (target.textContent ?? '').trim().slice(0, 120) });
      }
    };
    document.addEventListener('click', onClick, { capture: true, passive: true });
    disposers.push(() => document.removeEventListener('click', onClick, true));
  }

  const onHidden = () => { if (document.visibilityState === 'hidden') void flush(); };
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', onHidden);
    disposers.push(() => document.removeEventListener('visibilitychange', onHidden));
  }

  return {
    page,
    event,
    consent(value) {
      allowed = value === true || value === 'granted';
      if (!allowed) { queue.length = 0; queuedIds.clear(); clearTimer(); }
    },
    flush,
    destroy() {
      if (destroyed) return;
      void flush();
      destroyed = true;
      clearTimer();
      disposers.splice(0).forEach((dispose) => dispose());
    }
  };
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

export function trackerOptionsFromScript(script: HTMLScriptElement | null): TrackerOptions | undefined {
  const writeKey = script?.dataset.writeKey?.trim();
  if (!script || !writeKey) return undefined;
  return {
    writeKey,
    endpoint: script.dataset.endpoint || '/api/collect',
    autoTrack: script.dataset.autoTrack !== 'false',
    respectDnt: script.dataset.respectDnt !== 'false',
    gpcMode: script.dataset.gpcMode === 'deny' ? 'deny' : 'reduce',
    consent: script.dataset.consent === 'denied' ? 'denied' : 'granted'
  };
}

if (typeof window !== 'undefined') {
  (window as typeof window & { Slimlytics?: unknown }).Slimlytics = { init, page, event, consent, createTracker, isIgnored };
  const options = trackerOptionsFromScript(document.currentScript as HTMLScriptElement | null);
  if (options) init(options);
}
