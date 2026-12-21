import { appHref, customPeriod, type SiteView } from './app-routes';

export type AttentionKind =
  | 'trackingOutage'
  | 'unusualTraffic'
  | 'newReferral'
  | 'organicDecline'
  | 'deviceConversionDrop'
  | 'aiReferralChange';
export type AttentionSort = 'priority' | 'opportunity';
export type AttentionDays = 7 | 14 | 28;

export interface AttentionFinding {
  siteId: string;
  siteName: string;
  kind: AttentionKind;
  severity: 'high' | 'medium' | 'low';
  score: number;
  opportunity: number;
  title: string;
  evidence: Record<string, unknown>;
  recommendation: string;
  link: { view: SiteView; days: number; from?: string; to?: string; filter: { dimension: string; value: string } | null };
}

export interface AttentionPartial {
  siteId: string;
  siteName: string;
  reason: 'shortHistory' | 'unavailable' | 'notChecked';
}

export interface AttentionReport {
  days: number;
  sort: AttentionSort;
  sitesChecked: number;
  findings: AttentionFinding[];
  partial: AttentionPartial[];
}

export const EMPTY_ATTENTION: AttentionReport = { days: 7, sort: 'priority', sitesChecked: 0, findings: [], partial: [] };

export const kindLabels: Record<AttentionKind, string> = {
  trackingOutage: 'Tracking outage',
  unusualTraffic: 'Unusual traffic',
  newReferral: 'New referral',
  organicDecline: 'Organic decline',
  deviceConversionDrop: 'Conversion drop',
  aiReferralChange: 'AI referrals'
};

export const partialReasons: Record<AttentionPartial['reason'], string> = {
  shortHistory: 'not enough history to compare yet',
  unavailable: 'data could not be read',
  notChecked: 'not checked (too many sites)'
};

/**
 * A link to the site's panel for the finding's period. The finding's subject (page, referrer,
 * device or channel) travels as `?focus=` so the panel can be read with it in mind.
 */
export function attentionHref(finding: AttentionFinding): string {
  const { from, to, days } = finding.link;
  const base = appHref(finding.siteId, finding.link.view, { period: from && to ? customPeriod(from, to) : days, compare: 'previous' });
  const filter = finding.link.filter;
  if (finding.link.view === 'settings') return base;
  const params = new URLSearchParams({ traffic: 'human' });
  if (filter) params.set('focus', `${filter.dimension}:${filter.value}`);
  return `${base}${base.includes('?') ? '&' : '?'}${params}`;
}

/** The focus a deep link carries, or null when absent or malformed. */
export function parseFocus(params: Pick<URLSearchParams, 'get'>): { dimension: string; value: string } | null {
  const raw = params.get('focus');
  const at = raw?.indexOf(':') ?? -1;
  if (!raw || at <= 0 || at === raw.length - 1) return null;
  return { dimension: raw.slice(0, at), value: raw.slice(at + 1) };
}

/** Findings and partial sites limited to the sites currently shown (null shows every site). */
export function scopeAttention(report: AttentionReport, siteIds: readonly string[] | null): AttentionReport {
  if (!siteIds) return report;
  const shown = new Set(siteIds);
  return {
    ...report,
    sitesChecked: shown.size - report.partial.filter((item) => shown.has(item.siteId) && item.reason === 'notChecked').length,
    findings: report.findings.filter((item) => shown.has(item.siteId)),
    partial: report.partial.filter((item) => shown.has(item.siteId))
  };
}

/** `quiet`: nothing to report and every site was judged; `partial`: some sites could not be. */
export function attentionState(report: AttentionReport): 'findings' | 'partial' | 'quiet' {
  if (report.findings.length) return 'findings';
  return report.partial.length ? 'partial' : 'quiet';
}

/** One line of evidence, e.g. "40 → 5 visitors" or "20% → 0% of 60 sessions". */
export function evidenceText(finding: AttentionFinding): string {
  const e = finding.evidence as Record<string, number | string | null | undefined>;
  switch (finding.kind) {
    case 'trackingOutage':
      return String(e.summary ?? '');
    case 'deviceConversionDrop':
      return `${e.previousRate}% → ${e.rate}% of ${e.sessions} sessions (was ${e.previousSessions})`;
    case 'newReferral':
      return `${e.current} visitors, none in the previous ${finding.link.days} days`;
    default:
      return `${e.previous} → ${e.current} visitors vs previous ${finding.link.days} days`;
  }
}
