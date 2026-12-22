// Revocable read-only share links: public stats pages, client links and embedded charts.
// See docs/SHARING.md. Anonymous reads use plain fetch without credentials, never the
// signed-in ApiClient, so a viewer's own session is never sent to a shared page's API call.

export type ShareKind = 'public' | 'client' | 'embed';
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
  { key: 'embed', label: 'Embedded chart', hint: 'An iframe snippet for another website.' }
];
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
      metrics: ShareMetric[];
      range: { from: string; to: string; days: number };
      data: SharedData;
    };

export function shareUrl(origin: string, kind: ShareKind, token: string) {
  return `${origin.replace(/\/+$/, '')}/${kind === 'embed' ? 'embed' : 'share'}/${encodeURIComponent(token)}`;
}

const escapeAttribute = (value: string) =>
  value.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

export function embedSnippet(origin: string, token: string, title: string) {
  return `<iframe src="${shareUrl(origin, 'embed', token)}" title="${escapeAttribute(title)}" width="100%" height="420" style="border:0" loading="lazy" referrerpolicy="no-referrer"></iframe>`;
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
