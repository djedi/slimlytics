/**
 * Disposable fixtures for the production-build browser suite. Every run creates its own account
 * and sites on the reserved `.example.test` domain; nothing here resembles customer data.
 */

export type TrafficView = 'human' | 'all';

export interface SeedEvent {
  kind: 'pageview' | 'custom';
  /** Path and query the browser reports; the backend strips sensitive query parameters. */
  path: string;
  /** Sent with the tracker's `webdriver` flag, so the backend counts it as automated traffic. */
  automated: boolean;
  name?: string;
  referrer?: string;
}

export interface SeedSite {
  name: string;
  domain: string;
  events: SeedEvent[];
}

export interface SeedPlan {
  sites: SeedSite[];
}

const human = (path: string, referrer?: string): SeedEvent => ({ kind: 'pageview', path, automated: false, referrer });
const bot = (path: string): SeedEvent => ({ kind: 'pageview', path, automated: true });
const custom = (name: string, path: string): SeedEvent => ({ kind: 'custom', name, path, automated: false });

/** A unique, DNS-safe pair of sites with a known mix of people, custom events and bots. */
export function seedPlan(runId: string): SeedPlan {
  const id = runId.toLowerCase().replace(/[^a-z0-9-]/g, '-').slice(0, 40);
  return {
    sites: [
      {
        name: `E2E Primary ${id}`,
        domain: `e2e-${id}-primary.example.test`,
        events: [
          human('/', 'https://referrer.example.test/post'),
          human('/'),
          human('/pricing'),
          // Privacy default: the email must be redacted before it is stored or rendered.
          human('/signup?email=person%40example.test'),
          custom('signup', '/signup'),
          bot('/'),
          bot('/')
        ]
      },
      {
        name: `E2E Secondary ${id}`,
        domain: `e2e-${id}-secondary.example.test`,
        events: [human('/'), human('/docs')]
      }
    ]
  };
}

export interface ExpectedTotals {
  pageViews: number;
  pages: Array<{ path: string; views: number }>;
}

/** What the dashboard must render for a site under a traffic view, for the seeded day. */
export function expectedTotals(site: SeedSite, view: TrafficView): ExpectedTotals {
  const counted = site.events.filter((event) => event.kind === 'pageview' && (view === 'all' || !event.automated));
  const pages = new Map<string, number>();
  for (const event of counted) {
    const path = event.path.split('?')[0];
    pages.set(path, (pages.get(path) ?? 0) + 1);
  }
  return {
    pageViews: counted.length,
    pages: [...pages].map(([path, views]) => ({ path, views }))
  };
}

/** The body the browser tracker would POST to `/api/collect/{writeKey}`. */
export function collectBody(event: SeedEvent, origin: string) {
  return {
    name: event.kind === 'pageview' ? 'pageview' : (event.name ?? 'custom'),
    url: `${origin}${event.path}`,
    referrer: event.referrer ?? null,
    title: 'Slimlytics E2E fixture',
    properties: event.kind === 'custom' ? { source: 'e2e' } : {},
    screenWidth: 1280,
    trackerVersion: 'e2e',
    webdriver: event.automated
  };
}
