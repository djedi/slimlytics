import { sanitizeUrl } from './sanitize.ts';

/** The slice of Playwright's Page the guard listens to (kept structural so Vitest can test it). */
export interface GuardedPage {
  on(event: 'pageerror', handler: (error: Error) => void): unknown;
  on(event: 'console', handler: (message: { type(): string; text(): string }) => void): unknown;
  on(event: 'response', handler: (response: { status(): number; url(): string; request(): { method(): string } }) => void): unknown;
  on(
    event: 'requestfailed',
    handler: (request: { url(): string; method(): string; failure(): { errorText: string } | null }) => void
  ): unknown;
}

export interface BrowserFailure {
  kind: 'pageerror' | 'console' | 'response' | 'requestfailed';
  url?: string;
  method?: string;
  status?: number;
}

/** Navigations and closed tabs cancel in-flight requests; that is not an application failure. */
const ABORTED = /ERR_ABORTED|NS_BINDING_ABORTED|cancelled|Load request cancelled/i;

/**
 * Collects everything that should fail a browser test: uncaught exceptions, console errors,
 * server errors and unexpected 4xx API responses, and failed requests. Every entry is sanitized
 * when recorded, so nothing sensitive is held even in memory longer than needed.
 */
export class BrowserGuard {
  private readonly entries: BrowserFailure[] = [];
  private readonly allowed: Array<{ status: number; url: RegExp }> = [];
  private readonly timeline: string[] = [];

  constructor(page: GuardedPage) {
    page.on('pageerror', () => {
      this.add({ kind: 'pageerror' });
    });
    page.on('console', (message) => {
      // Browsers also log every 4xx/5xx as "Failed to load resource"; the response listener
      // already judges those (and honours allowStatus), so don't double count them here.
      if (message.type() === 'error' && !/^Failed to load resource/i.test(message.text()))
        this.add({ kind: 'console' });
    });
    page.on('response', (response) => {
      const status = response.status();
      const url = response.url();
      const method = response.request().method();
      this.timeline.push(`${status} ${method} ${sanitizeUrl(url)}`);
      const api = sanitizeUrl(url).startsWith('/api/');
      if (status < 400 || (status < 500 && !api)) return;
      if (this.allowed.some((rule) => rule.status === status && rule.url.test(url))) return;
      this.add({ kind: 'response', url, method, status });
    });
    page.on('requestfailed', (request) => {
      const reason = request.failure()?.errorText ?? 'unknown';
      if (ABORTED.test(reason)) return;
      this.add({ kind: 'requestfailed', url: request.url(), method: request.method() });
    });
  }

  /** Marks a status as expected for matching URLs, e.g. a deliberate wrong-password attempt. */
  allowStatus(status: number, url: RegExp) {
    this.allowed.push({ status, url });
  }

  failures(): BrowserFailure[] {
    return [...this.entries];
  }

  /** A sanitized, JSON-safe report for CI artifacts. */
  report() {
    return { failures: this.entries, responses: this.timeline.slice(-50) };
  }

  private add(entry: BrowserFailure) {
    this.entries.push({
      ...entry,
      url: entry.url === undefined ? undefined : sanitizeUrl(entry.url)
    });
  }
}
