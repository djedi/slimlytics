/**
 * React Native (iOS and Android) integration: `@slimlytics/tracker/react-native`.
 *
 * No React Native import: the app passes in `Platform`, `AppState` and `Dimensions`, so the
 * package adds no native code or dependency. Feed `screen()` from React Navigation's `onReady`
 * and `onStateChange`, or from Expo Router's hooks. Deduplication, consent, disabling and
 * credential checks come from the router core in `./nextjs`.
 *
 * Native requests carry no Origin, and Android's default user agent looks like a script, so the
 * transport states both. React Native's `URL` was incomplete for years; only strings are used here.
 */
import { sha256 } from '@noble/hashes/sha2';
import { hexToBytes } from '@noble/hashes/utils';
import { fromByteArray } from 'base64-js';
import { collectorUrl, fetchTransport, TRACKER_VERSION, type Consent, type EventProperties, type Transport } from './index';
import {
  describeDiagnostics as describeWith,
  getNextAnalytics,
  PRIVATE_PREFIXES,
  resetNextAnalytics,
  validatePublicWriteKey,
  type NextAnalytics,
  type NextAnalyticsDiagnostics
} from './nextjs';

export { validatePublicWriteKey };

export interface ReactNativeAnalyticsOptions {
  /** The site's public write key. Never an API token: app bundles can be unpacked. */
  writeKey: string | undefined;
  /** Absolute collector URL, e.g. `https://analytics.example.com/api/collect`. */
  endpoint: string | undefined;
  /** One of the site's allowed origins, e.g. `https://app.example.com`. Screens are reported under it. */
  appOrigin: string | undefined;
  appendWriteKey?: boolean;
  consent?: Consent;
  disabled?: boolean;
  batchSize?: number;
  batchInterval?: number;
}

/** The parts of the `react-native` module the integration reads. */
export interface ReactNativeHost {
  Platform: {
    OS: string;
    Version: string | number;
    isPad?: boolean;
    constants?: object;
  };
  AppState: { addEventListener(type: 'change', listener: (state: string) => void): { remove(): void } };
  Dimensions: { get(dimension: 'window'): { width: number } };
}

/** A React Navigation route, or `{ name: route template, key: pathname }` for Expo Router. */
export interface ReactNativeRoute {
  name: string;
  /** Tells two instances of one screen apart. Kept on the device, never sent. */
  key?: string;
}

export type DeliveryResult = 'accepted' | 'originRefused' | 'unknownWriteKey' | 'rateLimited' | 'rejected' | 'serverError' | 'unreachable';
type ConfigurationProblem = 'unsupportedPlatform' | 'invalidEndpoint' | 'invalidAppOrigin';

export interface ReactNativeDiagnostics extends Omit<NextAnalyticsDiagnostics, 'reason'> {
  reason?: NextAnalyticsDiagnostics['reason'] | ConfigurationProblem;
  /** Outcome of the most recent collection request. */
  lastDelivery?: DeliveryResult;
}

export type InstallationCheck = { ok: true } | {
  ok: false;
  reason: NonNullable<ReactNativeDiagnostics['reason']> | Exclude<DeliveryResult, 'accepted'> | 'notACollector' | 'destroyed';
};

export interface ReactNativeAnalytics {
  /** Record the focused screen. Returns the event id, or undefined when skipped or not allowed. */
  screen(route: ReactNativeRoute | undefined): string | undefined;
  event(name: string, properties?: EventProperties): string | undefined;
  consent(value: Consent): void;
  flush(): Promise<boolean>;
  /** Local state; makes no request. */
  diagnostics(): ReactNativeDiagnostics;
  /** Ask the collector whether it accepts this key and origin. Records no event. */
  checkInstallation(): Promise<InstallationCheck>;
  destroy(): void;
}

const WRITE_KEY_VARIABLE = 'writeKey (EXPO_PUBLIC_SLIMLYTICS_WRITE_KEY in the example)';
const ORIGIN = /^https?:\/\/[a-z0-9.-]+(?::\d{1,5})?$/i;
const ENDPOINT = /^https:\/\/[a-z0-9.-]+(?::\d{1,5})?(?:\/[^\s\\?#@]*)?$/i;
/** Plain HTTP is for a collector on this machine, the Android emulator's host or the local network. */
const LOCAL_ENDPOINT = /^http:\/\/(?:localhost|127\.0\.0\.1|10(?:\.\d{1,3}){3}|192\.168(?:\.\d{1,3}){2}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d{1,3}){2})(?::\d{1,5})?(?:\/[^\s\\?#@]*)?$/i;

const MESSAGES: Record<ConfigurationProblem, string> = {
  unsupportedPlatform: 'only iOS and Android are supported; use the browser tracker on the web',
  invalidEndpoint: 'set endpoint to the absolute HTTPS collector URL, without credentials, query or fragment',
  invalidAppOrigin: 'set appOrigin to one of the site\'s Allowed origins, for example https://app.example.com'
};
const DELIVERY_HINTS: Partial<Record<DeliveryResult, string>> = {
  originRefused: 'the collector refused appOrigin; add it to Allowed origins in Settings',
  unknownWriteKey: 'the collector does not know this write key; check the key and endpoint',
  rateLimited: 'the collector is rate limiting this network',
  rejected: 'the collector rejected the last event',
  serverError: 'the collector failed; events are retried a few times',
  unreachable: 'the collector could not be reached; events are retried a few times'
};

function deliveryResult(status: number | undefined): DeliveryResult {
  if (status === undefined) return 'unreachable';
  if (status >= 200 && status < 300) return 'accepted';
  if (status === 403) return 'originRefused';
  if (status === 404) return 'unknownWriteKey';
  if (status === 429) return 'rateLimited';
  return status >= 500 ? 'serverError' : 'rejected';
}

/** Names this integration and the OS major.minor version; no device model or app identifiers. */
export function userAgent({ OS, Version, isPad, constants }: ReactNativeHost['Platform']): string {
  const androidRelease = constants && 'Release' in constants ? constants.Release : '';
  const release = /^\d+(?:\.\d+)?/.exec(String(OS === 'android' ? androidRelease : Version))?.[0] ?? '';
  const system = OS === 'android' ? `Linux; Android${release && ` ${release}`}`
    : `${isPad ? 'iPad; CPU OS' : 'iPhone; CPU iPhone OS'} ${release.replace('.', '_')} like Mac OS X`;
  return `SlimlyticsReactNative/${TRACKER_VERSION} (${system})`;
}

/**
 * Path reported for a screen. Expo Router groups such as `(tabs)` are dropped. Pass route names or
 * templates (`/users/[id]`); segments that look like identifiers are still replaced with `:id`.
 */
export function screenPath(name: string): string {
  const segments = name.split(/[?#]/)[0].split('/').filter((part) => part && !/^\(.*\)$/.test(part));
  return `/${segments.map((part) => {
    if (part.length > 64 || /@|^\d+$|^(?=.*\d)[a-z0-9_-]{16,}$/i.test(part)) return ':id';
    try {
      return encodeURIComponent(part).replace(/%5B/g, '[').replace(/%5D/g, ']');
    } catch {
      return ':id'; // Not valid Unicode.
    }
  }).join('/')}`;
}

// One app, one focused screen: the core asks for its address whenever it records something.
let currentUrl = '';
const pageUrl = () => currentUrl;

interface Connection { signature: string; transport: Transport; last?: DeliveryResult }
let connection: Connection | undefined;
let current: {
  core: NextAnalytics;
  appState: ReactNativeHost['AppState'];
  problem?: ConfigurationProblem;
  analytics: ReactNativeAnalytics;
  stop(): void;
} | undefined;

function findProblem(options: ReactNativeAnalyticsOptions, host: ReactNativeHost): ConfigurationProblem | undefined {
  if (host.Platform.OS !== 'ios' && host.Platform.OS !== 'android') return 'unsupportedPlatform';
  if (!ENDPOINT.test(options.endpoint ?? '') && !LOCAL_ENDPOINT.test(options.endpoint ?? '')) return 'invalidEndpoint';
  try {
    const endpoint = decodeURIComponent(options.endpoint!).toLowerCase();
    if (PRIVATE_PREFIXES.some(prefix => endpoint.includes(`/${prefix}`))) return 'invalidEndpoint';
  } catch {
    return 'invalidEndpoint';
  }
  if (!ORIGIN.test(options.appOrigin ?? '')) return 'invalidAppOrigin';
  return undefined;
}

/**
 * App-wide instance; equivalent options return the same object, so it is safe to call on every
 * render. Configuration mistakes never throw: they are logged once and reported by `diagnostics()`.
 */
export function getReactNativeAnalytics(options: ReactNativeAnalyticsOptions, host: ReactNativeHost): ReactNativeAnalytics {
  const { writeKey, appendWriteKey, consent, batchSize, batchInterval } = options;
  const problem = findProblem(options, host);
  const origin = problem ? '' : options.appOrigin!.toLowerCase();
  const endpoint = problem ? '' : options.endpoint!;
  const headers = { origin, 'user-agent': userAgent(host.Platform) };

  // The core compares transports by identity, so keep one per origin.
  const signature = JSON.stringify([origin, headers['user-agent'], endpoint, writeKey?.trim(), appendWriteKey]);
  if (connection?.signature !== signature) {
    const next: Connection = {
      signature,
      transport: fetchTransport({
        headers,
        screenWidth: () => Math.round(host.Dimensions.get('window').width),
        onResult: (status) => { next.last = deliveryResult(status); }
      })
    };
    connection = next;
    currentUrl = `${origin}/`;
  }
  const link = connection;

  const core = getNextAnalytics({
    writeKey, endpoint, appendWriteKey, consent, batchSize, batchInterval, pageUrl,
    transport: link.transport,
    disabled: Boolean(options.disabled || problem),
    writeKeyVariable: WRITE_KEY_VARIABLE
  });
  const reported = options.disabled ? undefined : problem;
  if (current?.core === core && current.problem === reported && current.appState === host.AppState) return current.analytics;
  current?.stop();

  const active = core.diagnostics().status === 'active';
  const subscription = active
    ? host.AppState.addEventListener('change', (state) => { if (state === 'background') void core.flush(); })
    : undefined;

  const analytics: ReactNativeAnalytics = {
    screen(route) {
      if (!active || current?.analytics !== analytics || !route?.name) return undefined;
      const path = screenPath(route.name);
      currentUrl = origin + path;
      return core.route(path, route.key);
    },
    event: (name, properties) => core.event(name, properties),
    consent: (value) => core.consent(value),
    flush: () => core.flush(),
    diagnostics() {
      const state = core.diagnostics();
      return {
        ...state,
        ...(reported && state.reason === 'disabled' ? { status: 'misconfigured' as const, reason: reported } : {}),
        ...(active && link.last ? { lastDelivery: link.last } : {})
      };
    },
    async checkInstallation() {
      const state = analytics.diagnostics();
      if (state.reason) return { ok: false, reason: state.reason };
      if (state.status !== 'active') return { ok: false, reason: 'destroyed' };
      const key = writeKey!.trim();
      const url = collectorUrl(endpoint, key, appendWriteKey);
      try {
        const response = await fetch(url, { method: 'GET', headers, credentials: 'omit' });
        const result = deliveryResult(response.status);
        if (result !== 'accepted') return { ok: false, reason: result };
        const body = await response.json().catch(() => undefined) as { status?: unknown; keyFingerprint?: unknown } | undefined;
        if (body?.status !== 'ok' || typeof body.keyFingerprint !== 'string') return { ok: false, reason: 'notACollector' };
        // Match backend collection_probe: a first-party proxy might point at another site.
        const expected = fromByteArray(sha256(hexToBytes(key.replace(/-/g, ''))));
        return body.keyFingerprint === expected ? { ok: true } : { ok: false, reason: 'unknownWriteKey' };
      } catch {
        return { ok: false, reason: 'unreachable' };
      }
    },
    destroy() {
      subscription?.remove();
      core.destroy();
    }
  };
  current = { core, appState: host.AppState, problem: reported, analytics, stop: () => subscription?.remove() };
  const state = analytics.diagnostics();
  // The core has already logged write key problems.
  if (state.reason && state.reason === reported) console.warn(describeDiagnostics(state));
  return analytics;
}

export function describeDiagnostics(d: ReactNativeDiagnostics): string {
  const { reason } = d;
  if (reason && reason in MESSAGES) return `Slimlytics ${d.status}: ${MESSAGES[reason as ConfigurationProblem]}`;
  const hint = d.lastDelivery && DELIVERY_HINTS[d.lastDelivery];
  return describeWith(d as NextAnalyticsDiagnostics, WRITE_KEY_VARIABLE) + (hint ? `: ${hint}` : '');
}

/** Destroys the app-wide instance (tests and hot reload). */
export function resetReactNativeAnalytics(): void {
  current?.stop();
  current = undefined;
  connection = undefined;
  currentUrl = '';
  resetNextAnalytics();
}
