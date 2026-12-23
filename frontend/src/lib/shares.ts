// Revocable read-only share links: public stats pages, client links and embedded charts.
// See docs/SHARING.md. Anonymous reads use plain fetch without credentials, never the
// signed-in ApiClient, so a viewer's own session is never sent to a shared page's API call.

export type ShareKind = 'public' | 'client' | 'embed' | 'badge';
/** Badges show only the highest milestone reached unless the owner opts in to `exact`. */
export type BadgePrecision = 'milestone' | 'exact';
export type ShareStatus = 'active' | 'expired' | 'revoked';
export type ShareMetric =
  | 'visitors'
  | 'pageViews'
  | 'sessions'
  | 'bounceRate'
  | 'avgDuration'
  | 'trend'
  | 'pages'
  | 'referrers'
  | 'countries'
  | 'devices'
  | 'campaigns';

/** Everything an owner may publish; mirrors `METRICS` in backend/src/shares.rs. */
export const SHARE_METRICS: { key: ShareMetric; label: string }[] = [
  { key: 'visitors', label: 'Visitors' },
  { key: 'pageViews', label: 'Page views' },
  { key: 'sessions', label: 'Sessions' },
  { key: 'bounceRate', label: 'Bounce rate' },
  { key: 'avgDuration', label: 'Visit duration' },
  { key: 'trend', label: 'Traffic chart' },
  { key: 'pages', label: 'Top pages' },
  { key: 'referrers', label: 'Top referrers' },
  { key: 'countries', label: 'Countries' },
  { key: 'devices', label: 'Devices' },
  { key: 'campaigns', label: 'Campaigns' }
];
export const SHARE_KINDS: { key: ShareKind; label: string; hint: string }[] = [
  { key: 'public', label: 'Public stats page', hint: 'Anyone with the link can read it unless you set a password.' },
  { key: 'client', label: 'Client link', hint: 'Anyone can forward this link. Set a password for sensitive reports.' },
  { key: 'embed', label: 'Embedded chart', hint: 'An iframe snippet for another website.' },
  {
    key: 'badge',
    label: 'Traffic badge',
    hint: 'A small public SVG image showing one milestone such as “10K+ visitors”. Anyone can view it, so badges cannot have a password.'
  }
];
/** Totals a badge may show; mirrors `BADGE_METRICS` in backend/src/badges.rs. */
export const BADGE_METRICS = SHARE_METRICS.filter((m) => ['visitors', 'pageViews', 'sessions'].includes(m.key));
export const SHARE_RANGES = [7, 28, 30, 90, 365];

export interface ShareLink {
  id: string;
  kind: ShareKind;
  label: string;
  tokenHint: string;
  metrics: ShareMetric[];
  rangeDays: number;
  hasPassword: boolean;
  expiresAt: string | null;
  attribution: boolean;
  /** Badges only. */
  precision?: BadgePrecision | null;
  /** Client branding (#161). Inactive while the site is outside that portfolio. */
  branding?: { name: string | null; active: boolean } | null;
  status: ShareStatus;
  revokedAt: string | null;
  lastViewedAt: string | null;
  createdAt: string;
  /** Only present in the response that created the link. */
  token?: string;
}
export interface ShareList {
  shares: ShareLink[];
  limit: number;
}
export interface ShareInput {
  kind: ShareKind;
  label?: string;
  metrics: ShareMetric[];
  rangeDays: number;
  password?: string;
  expiresAt?: string | null;
  attribution: boolean;
  /** Badges only. */
  precision?: BadgePrecision;
  /** Applies one of the caller's portfolio brands. Not for badges. */
  portfolioId?: string | null;
}

export interface SharedBrand {
  name: string;
  accentColor: string | null;
  footer: string;
  logo: string | null;
}
export interface SharedMetric {
  current: number;
  previous: number;
  changePercent: number | null;
}
export interface SharedRow {
  value: string;
  views: number;
  visitors: number;
}
export interface SharedData {
  stats: Partial<Record<'visitors' | 'pageViews' | 'sessions', SharedMetric>> & { bounceRate?: number; avgDuration?: number };
  trend?: { date: string; visitors: number; pageViews: number }[];
  reports: Partial<Record<ShareMetric, SharedRow[]>>;
}
export type SharedView =
  | { locked: true; kind: ShareKind; attribution: boolean }
  | {
      locked: false;
      kind: ShareKind;
      label: string;
      siteName: string;
      attribution: boolean;
      brand?: SharedBrand | null;
      metrics: ShareMetric[];
      range: { from: string; to: string; days: number };
      data: SharedData;
    };

/** Neutral until the link says otherwise, so a white-label page never flashes the product name. */
export function sharedTitle(view: SharedView | null): string {
  if (!view || view.locked) return 'Shared dashboard';
  if (view.brand) return `${view.label} · ${view.brand.name}`;
  return view.attribution ? `${view.label} · Slimlytics` : view.label;
}

export function shareUrl(origin: string, kind: ShareKind, token: string) {
  return `${origin.replace(/\/+$/, '')}/${kind === 'embed' ? 'embed' : 'share'}/${encodeURIComponent(token)}`;
}

const escapeAttribute = (value: string) =>
  value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

export function embedSnippet(origin: string, token: string, title: string) {
  return `<iframe src="${shareUrl(origin, 'embed', token)}" title="${escapeAttribute(title)}" width="100%" height="420" style="border:0" loading="lazy" referrerpolicy="no-referrer"></iframe>`;
}

/** The public badge image. A relative API base (the default `/api`) is resolved against `origin`. */
export function badgeUrl(origin: string, apiBase: string, token: string) {
  const base = /^https?:\/\//i.test(apiBase) ? apiBase : `${origin.replace(/\/+$/, '')}/${apiBase.replace(/^\/+/, '')}`;
  return `${base.replace(/\/+$/, '')}/shared/${encodeURIComponent(token)}/badge.svg`;
}

const escapeMarkdown = (value: string) => value.replace(/[\\[\]<>]/g, (c) => `\\${c}`);

/** Copyable HTML and Markdown. With attribution the badge links to this Slimlytics instance. */
export function badgeSnippets(origin: string, apiBase: string, token: string, label: string, attribution: boolean) {
  const src = badgeUrl(origin, apiBase, token);
  const alt = `${label} traffic milestone badge`;
  const home = `${origin.replace(/\/+$/, '')}/`;
  const img = `<img src="${escapeAttribute(src)}" alt="${escapeAttribute(alt)}" height="20" loading="lazy" referrerpolicy="no-referrer">`;
  const image = `![${escapeMarkdown(alt)}](${src})`;
  return attribution
    ? { html: `<a href="${escapeAttribute(home)}" rel="noopener">${img}</a>`, markdown: `[${image}](${home})` }
    : { html: img, markdown: image };
}

export function statusLabel(link: Pick<ShareLink, 'status'>) {
  return { active: 'Active', expired: 'Expired', revoked: 'Revoked' }[link.status];
}

export class SharedError extends Error {
  constructor(readonly status: number, message: string) {
    super(message);
  }
}

const unavailable = 'This shared dashboard is no longer available. It may have been revoked or expired.';

export async function fetchShared(base: string, token: string, access: string | null, fetcher: typeof fetch = fetch): Promise<SharedView> {
  const response = await fetcher(`${base.replace(/\/+$/, '')}/shared/${encodeURIComponent(token)}`, {
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    headers: { accept: 'application/json', ...(access ? { 'x-share-access': access } : {}) }
  });
  if (response.status === 429) throw new SharedError(429, 'Too many requests. Try again in a minute.');
  if (!response.ok) throw new SharedError(response.status, unavailable);
  return (await response.json()) as SharedView;
}

export async function unlockShared(base: string, token: string, password: string, fetcher: typeof fetch = fetch) {
  const response = await fetcher(`${base.replace(/\/+$/, '')}/shared/${encodeURIComponent(token)}/unlock`, {
    method: 'POST',
    credentials: 'omit',
    referrerPolicy: 'no-referrer',
    headers: { accept: 'application/json', 'content-type': 'application/json' },
    body: JSON.stringify({ password })
  });
  if (response.status === 401) throw new SharedError(401, 'That password is not correct.');
  if (response.status === 429) throw new SharedError(429, 'Too many attempts. Try again in a minute.');
  if (!response.ok) throw new SharedError(response.status, unavailable);
  return (await response.json()) as { accessToken: string; expiresAt: string };
}

/** Unlocks are kept per tab and per link only. */
export const accessKey = (token: string) => `slimlytics_share_access:${token}`;
