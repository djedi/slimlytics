// White-label branding for client portfolios (#161). See docs/WHITE_LABEL.md. The server enforces
// every rule here; these helpers keep the UI honest and re-check anything placed in an export.
import type { PortfolioGroup } from './portfolio.ts';
import type { ShareMetric } from './shares.ts';

export type BrandTemplate = 'overview' | 'acquisition' | 'full';

export interface PortfolioBrand {
  displayName: string;
  accentColor: string | null;
  footer: string;
  /** Whether "by Slimlytics" stays visible to clients. */
  attribution: boolean;
  template: BrandTemplate;
  /** A `data:` URL, so a client's browser never requests the logo from anywhere. */
  logo: string | null;
}

/** Omitted fields keep their value; empty strings clear the color or footer. */
export interface BrandInput {
  displayName?: string;
  accentColor?: string;
  footer?: string;
  attribution?: boolean;
  template?: BrandTemplate;
}

/** What a site may be branded with: metadata only, the assets load when one is chosen. */
export interface BrandChoice {
  id: string;
  portfolioName: string;
  displayName: string;
  template: BrandTemplate;
  siteIds: string[];
}

/** Mirrors `TEMPLATES` in backend/src/branding.rs. */
export const BRAND_TEMPLATES: { key: BrandTemplate; label: string; hint: string; metrics: ShareMetric[] }[] = [
  {
    key: 'overview',
    label: 'Overview',
    hint: 'Visitors, page views, sessions and the traffic chart.',
    metrics: ['visitors', 'pageViews', 'sessions', 'trend']
  },
  {
    key: 'acquisition',
    label: 'Acquisition',
    hint: 'Overview plus referrers, countries, campaigns and AI referrals.',
    metrics: ['visitors', 'pageViews', 'sessions', 'trend', 'referrers', 'countries', 'campaigns']
  },
  {
    key: 'full',
    label: 'Full',
    hint: 'Every shareable metric, including page paths, and traffic records.',
    metrics: ['visitors', 'pageViews', 'sessions', 'bounceRate', 'avgDuration', 'trend', 'pages', 'referrers', 'countries', 'devices', 'campaigns']
  }
];

export function allowedMetrics(template: BrandTemplate): ShareMetric[] {
  return (BRAND_TEMPLATES.find((t) => t.key === template) ?? BRAND_TEMPLATES[0]).metrics;
}

/** Only portfolios that contain the site, so one client's branding is never offered for another's. */
export function brandsForSite(groups: PortfolioGroup[], siteId: string): BrandChoice[] {
  return groups.flatMap((group) =>
    group.brand && group.siteIds.includes(siteId)
      ? [{ id: group.id, portfolioName: group.name, displayName: group.brand.displayName, template: group.brand.template, siteIds: group.siteIds }]
      : []
  );
}

export const MAX_LOGO_BYTES = 128 * 1024;

/** A quick check before uploading; the server inspects the actual bytes. Empty when acceptable. */
export function logoProblem(file: Pick<File, 'type' | 'size'>): string {
  if (file.type !== 'image/png' && file.type !== 'image/jpeg') return 'Choose a PNG or JPEG image.';
  if (file.size > MAX_LOGO_BYTES) return 'The logo must be 128 KB or smaller.';
  return '';
}

export function safeLogo(value: string | null | undefined): string | null {
  return value && /^data:image\/(?:png|jpeg);base64,[A-Za-z0-9+/]+={0,2}$/.test(value) ? value : null;
}

export function safeAccent(value: string | null | undefined): string | null {
  return value && /^#[0-9a-f]{6}$/i.test(value) ? value : null;
}
