import { DEFAULT_RANGE, periodDates, periodDays, type DateRange, type Period } from './app-routes';
import { trafficQuery, type TrafficView } from './traffic-view';
import { EMPTY_PORTFOLIO, type Portfolio, type PortfolioGroup } from './portfolio';
import type { BriefingCadence, BriefingDelivery, BriefingInput, BriefingPreview, BriefingSettings, BriefingSubscription, ClientReportPreview, ClientReportSettings } from './briefings';
import type { BrandInput, PortfolioBrand } from './branding';
import type { AlertKind, AlertNotification, AlertRule, AlertRuleInput, AlertRuleList, NotificationList } from './alerts';
import type { AlertDestination, DestinationInput, DestinationList } from './alertDestinations';
import type { AgentKey, AgentKeyActivity, AgentKeyCreated, AgentKeyInput } from './agentKeys';
import type { ShareInput, ShareLink, ShareList } from './shares';
import { EMPTY_ATTENTION, type AttentionDays, type AttentionReport, type AttentionSort } from './attention';

export interface TrendPoint { date: string; visitors: number; pageViews: number }
/** One local hour of a single-day range; the counts are null for hours that have not started yet. */
export interface HourTotal { hour: number; visitors: number | null; pageViews: number | null }
/** One local hour of a single-day range, beside the same hour of the day it is compared with. */
export interface HourPoint extends HourTotal { previousVisitors: number; previousPageViews: number }
export interface Overview { visitors: number; previousVisitors?: number; sessions: number; pageViews: number; bounceRate: number; avgDuration: number; change: number; currentOnline: number; trend: TrendPoint[]; hourly?: HourPoint[] }
/** A site card's overview: all-sites summaries carry a single day's hours without the comparison day. */
/** Revenue in one currency for a period and its comparison window; `currency` is null when events sent none. */
export interface SiteRevenue { currency: string | null; current: number; previous: number }
export type SiteOverview = Omit<Overview, 'hourly'> & { hourly?: HourTotal[]; revenue?: SiteRevenue[]; summaryDates?: { from: string; to: string } };
export type AntiAdblockServer = 'caddy' | 'nginx' | 'apache';
export interface AntiAdblockSettings { serverType: AntiAdblockServer; jsPath: string; beaconPath: string }
export interface BillingPlan { id: string; name: string; sites: number | null; dailyPageViews: number | null; monthlyPriceCents: number; annualPriceCents: number; currency: string; intervals?: ('month' | 'year')[] }
export interface BillingStatus {
  enabled: boolean;
  plan?: BillingPlan;
  planSource?: 'default' | 'stripe' | 'admin';
  subscriptionStatus?: string | null;
  interval?: 'month' | 'year' | null;
  currentPeriodEnd?: string | null;
  hasBillingAccount?: boolean;
  usage?: { sites: number; pageViewsToday: number };
  plans?: BillingPlan[];
  checkoutAvailable?: boolean;
}
/** `serverWriteKey` and `proxyKey` are only returned to site owners and admins (`canManageKeys`); everyone gets the `…abcd` hints. */
export interface Site { id: string; name: string; domain: string; writeKey: string; serverWriteKey?: string; proxyKey?: string; serverWriteKeyHint?: string; proxyKeyHint?: string; canManageKeys?: boolean; timezone?: string; allowedOrigins?: string[]; retentionDays?: number; antiAdblockServer: AntiAdblockServer; antiAdblockJsPath: string; antiAdblockBeaconPath: string; iconMode?: SiteIconMode; iconBackground?: string | null; iconBackgroundEnd?: string | null; iconForeground?: string | null; iconUpdatedAt?: string | null; internalDomains?: string[]; excludedPaths?: string[]; heatmapPaths?: string[]; overview?: SiteOverview }
export type SiteIconMode = 'initials' | 'favicon';
/** Colors are #rrggbb; empty or null means automatic. */
export interface SiteIconSettings { mode: SiteIconMode; background?: string | null; backgroundEnd?: string | null; foreground?: string | null }
/** The stored favicon; versioned so a re-fetch shows up despite caching. */
export function siteIconUrl(base: string, site: Pick<Site, 'id' | 'iconUpdatedAt'>) { return `${base.replace(/\/$/, '')}/sites/${site.id}/icon?v=${encodeURIComponent(site.iconUpdatedAt ?? '')}`; }
export interface User { id: string; email: string; name?: string; createdAt?: string; isAdmin?: boolean; mfaVerified?: boolean; passkeyCount?: number }
export interface AuthResponse { token?: string; accessToken?: string; refreshToken?: string; expiresIn?: number; user?: User }
export interface SessionTokens { token: string; refreshToken: string }
/** Where the access and refresh tokens live between page loads. */
export interface SessionStore { load(): SessionTokens; save(tokens: SessionTokens): void; clear(): void }
export interface AccountSession { id: string; authMethod: 'password' | 'passkey'; userAgent?: string | null; createdAt: string; lastUsedAt: string; expiresAt: string; mfaVerified: boolean; current: boolean }
export interface PasskeySummary { id: string; name: string; createdAt: string; lastUsedAt?: string | null }
export interface WebAuthnChallenge { challengeId: string; options: Record<string, unknown> }
export interface AdminOverview { users: number; admins: number; disabledUsers: number; signupsLast7Days: number; sites: number; activeUsersLast7Days: number }
export interface AdminUser { id: string; email: string; createdAt: string; lastLoginAt?: string | null; disabledAt?: string | null; isAdmin: boolean; siteCount: number; passkeyCount: number; activeSessions: number; plan?: string | null }
export interface AdminUserDetail {
  user: { id: string; email: string; createdAt: string; lastLoginAt?: string | null; disabledAt?: string | null; isAdmin: boolean; plan?: string | null; subscriptionStatus?: string | null };
  sites: { id: string; name: string; domain: string; role: string; createdAt: string }[];
  sessions: { id: string; authMethod: string; userAgent?: string | null; createdAt: string; lastUsedAt: string; expiresAt: string }[];
  passkeys: PasskeySummary[];
  activeApiTokens: number;
}
export interface AdminAuditEntry { id: number; actorEmail: string; action: string; targetUserId?: string | null; targetEmail?: string | null; metadata: Record<string, unknown>; createdAt: string }

const TOKEN_KEY = 'slimlytics_token';
const REFRESH_KEY = 'slimlytics_refresh_token';
/** The browser's session: shared by every tab through localStorage. */
export const browserSession: SessionStore = {
  load: () => ({ token: localStorage.getItem(TOKEN_KEY) ?? '', refreshToken: localStorage.getItem(REFRESH_KEY) ?? '' }),
  save: ({ token, refreshToken }) => {
    localStorage.setItem(TOKEN_KEY, token);
    localStorage.setItem(REFRESH_KEY, refreshToken);
  },
  clear: () => {
    localStorage.removeItem(TOKEN_KEY);
    localStorage.removeItem(REFRESH_KEY);
  }
};

const SESSION_LOCK = 'slimlytics-session';
let localQueue: Promise<unknown> = Promise.resolve();
/**
 * Serializes refresh and sign-out across tabs (Web Locks) or, without that API, within this
 * page, so two refreshes never spend the same refresh token and a refresh that is still in
 * flight can never restore a session after sign-out.
 */
function sessionLocks() {
  return typeof navigator === 'undefined' ? undefined : (navigator as Navigator & { locks?: LockManager }).locks;
}
async function withSessionLock<T>(task: () => Promise<T>): Promise<T> {
  const locks = sessionLocks();
  if (locks) return locks.request(SESSION_LOCK, task);
  const run = localQueue.then(task, task);
  localQueue = run.catch(() => undefined);
  return run;
}

/** The account a session JWT belongs to (its `sub` claim), or undefined if unreadable. */
export function tokenSubject(token: string): string | undefined {
  try {
    const payload = token.split('.')[1];
    if (!payload) return undefined;
    const json = atob(payload.replace(/-/g, '+').replace(/_/g, '/'));
    const sub = (JSON.parse(json) as { sub?: unknown }).sub;
    return typeof sub === 'string' ? sub : undefined;
  } catch {
    return undefined;
  }
}

// Requests that must never trigger a refresh-and-retry. Single-use WebAuthn ceremonies
// return 401 for a failed or expired assertion, which says nothing about the session.
const sessionlessPaths = ['/auth/login', '/auth/register', '/auth/refresh', '/auth/logout', '/auth/passkey/', '/auth/mfa/finish', '/account/passkeys/register/finish', '/briefings/unsubscribe'];
/** How long to wait for another tab's refresh to land when Web Locks are unavailable. */
export const sessionTiming = { settleMs: 1500 };
export interface ReportRow { label: string; value: number; visitors?: number; secondary?: string; change?: number }
export interface Visitor { id: string; country: string; region?: string; city?: string; device?: string; browser?: string; page?: string; lastSeen?: string; sessions?: number }
export interface LiveEvent { id: string; type: string; page: string; visitorId?: string; country?: string; city?: string; timestamp: string; referrer?: string }
export interface Goal { id: string; name: string; type: string; target: string; conversions?: number; conversionRate?: number }
export interface CollectionHealth {
  acceptedTotal: number;
  rejectedTotal: number;
  lastAcceptedAt?: string | null;
  lastRejectedAt?: string | null;
  lastRejectionCode?: string | null;
  lastTrackerVersion?: string | null;
  /** Whether the current silence is normal for the site's traffic, with remedies. */
  cadence?: TrackingCadence;
}
export type CadenceState = 'noData' | 'healthy' | 'quiet' | 'delayed' | 'outage';
export interface TrackingCadence {
  state: CadenceState;
  lastEventAt: string | null;
  silentMinutes: number | null;
  typicalGapMinutes: number | null;
  expectedEvents: number | null;
  windowEvents: number;
  rejecting: boolean;
  summary: string;
  remedies: string[];
}
export type InstallationCheckId = 'page' | 'scriptTag' | 'duplicateScripts' | 'firstPartyProxy' | 'scriptLoad' | 'beacon' | 'writeKey' | 'origin' | 'csp' | 'spa' | 'ingestion';
export interface InstallationCheck { id: InstallationCheckId; status: 'pass' | 'warn' | 'fail' | 'skip'; summary: string; remedy?: string }
export interface InstallationReport {
  checkedAt: string;
  requestedUrl: string;
  finalUrl: string | null;
  checks: InstallationCheck[];
  cadence: TrackingCadence;
}
export interface Journey { steps: string[]; sessions: number; visitors: number }
export interface Attribution {
  source: string;
  medium: string;
  campaign: string;
  visitors: number;
  conversions: number;
  revenue: number;
}
export interface Anomaly {
  date: string;
  metric: 'pageViews';
  value: number;
  baseline: number;
  deviationPercent: number;
  direction: 'up' | 'down';
}
export interface Annotation { id: string; siteId: string; occurredOn: string; label: string; createdAt: string }
export interface FunnelStep { label: string; eventName?: string; path?: string }
export interface Funnel { id: string; name: string; steps: FunnelStep[]; createdAt: string }
export interface FunnelReportStep { index: number; label: string; visitors: number; conversionRate: number }
export interface FunnelReport { id: string; name: string; from: string; to: string; steps: FunnelReportStep[] }
export interface SearchConsoleStatus {
  configured: boolean;
  connected: boolean;
  propertyUrl?: string | null;
  lastSyncedAt?: string | null;
  lastError?: string | null;
}
export interface SearchConsoleRow {
  value: string;
  clicks: number;
  impressions: number;
  ctr: number;
  position: number;
}
export type SearchConsoleDimension = 'query' | 'page' | 'country' | 'device' | 'date';
/** What Slimlytics did about a verification record with the user's Porkbun keys. */
export interface DnsAutomation {
  provider: 'porkbun';
  status: 'created' | 'exists' | 'failed';
  zone?: string;
  message?: string;
}
export interface PorkbunStatus { configured: boolean; connected: boolean; apiKeyHint?: string | null }
export interface SearchConsoleProperty {
  propertyUrl: string;
  verificationMethod: 'DNS_TXT';
  dnsRecord: { type: 'TXT'; name: string; value: string };
  /** Absent or null when the user has not connected Porkbun. */
  dnsAutomation?: DnsAutomation | null;
}
export interface BingStatus {
  configured: boolean;
  /** This deployment has a Bing OAuth client, so connecting is a Bing sign-in. */
  oauthConfigured?: boolean;
  authKind?: 'api_key' | 'oauth';
  connected: boolean;
  siteUrl?: string | null;
  lastSyncedAt?: string | null;
  lastError?: string | null;
}
/** A site Slimlytics added to Bing, and the ways to prove ownership so Bing can verify it. */
export type BingSiteSetup =
  /** Bing already had the site verified; the connection is now matched to it. */
  | { siteUrl: string; verified: true }
  | {
      siteUrl: string;
      verified: false;
      /** `name` is relative to the domain; `fqdn` is the absolute name, with a trailing dot. */
      dnsRecord: { type: 'CNAME'; name: string; fqdn: string; value: string };
      metaTag: string;
      xmlFile: { path: string; content: string };
      dnsAutomation?: DnsAutomation | null;
    };
/** Bing reports queries and pages but no countries or devices; `date` is daily site totals. */
export type BingDimension = 'query' | 'page' | 'date';
/** A Bing row; `rankedImpressions` are the impressions its position averages over. */
export interface BingRow extends SearchConsoleRow { rankedImpressions: number }
/** Why an SEO check was not run; an unevaluated check found nothing only because it never looked. */
export type SeoCheckReason = 'notConnected' | 'noData' | 'insufficientCoverage' | 'missingDimension';
export interface SeoCheck { evaluated: boolean; reason?: SeoCheckReason }
export interface SeoPeriodCoverage { from: string; to: string; days: number; coveredDays: number; ratio: number }
export interface SeoThresholds {
  minImpressions: number; minPreviousClicks: number; minPreviousImpressions: number; minCoverage: number;
  minPosition: number; maxPosition: number; risingGrowth: number; decayDrop: number; limit: number;
}
export interface SeoQuickWin {
  query: string; clicks: number; impressions: number; ctr: number; position: number; expectedCtr: number;
  ctrGap: number; potentialClicks: number; evidence: { coveredDays: number; rankedImpressions: number };
}
/** `null` previous values mean the engine reported no row for the query then, not zero. */
export interface SeoRisingQuery {
  query: string; impressions: number; previousImpressions: number | null; impressionsPerDay: number;
  previousImpressionsPerDay: number | null; growth: number | null; previouslyReported: boolean; clicks: number;
  previousClicks: number | null; position: number | null; previousPosition: number | null; increasePerDay: number | null;
}
export interface SeoDecayingPage {
  page: string; clicks: number; previousClicks: number; clicksPerDay: number; previousClicksPerDay: number; change: number;
  firstHalfClicksPerDay: number; secondHalfClicksPerDay: number; impressions: number; previousImpressions: number;
  position: number | null; previousPosition: number | null; lostClicksPerDay: number;
}
export interface SeoInactivePage {
  page: string; impressions: null; clicks: null; previousImpressions: number; previousClicks: number;
  previousPosition: number | null; lastSeen: string | null;
}
/** One engine's SEO opportunities; Google and Bing are never summed. */
export interface SeoSourceReport {
  source: 'google' | 'bing'; connected: boolean; comparable: boolean;
  coverage: { current: SeoPeriodCoverage; previous: SeoPeriodCoverage };
  thresholds: SeoThresholds;
  checks: Record<'quickWins' | 'risingQueries' | 'decayingPages' | 'inactivePages', SeoCheck>;
  quickWins: SeoQuickWin[]; risingQueries: SeoRisingQuery[]; decayingPages: SeoDecayingPage[]; inactivePages: SeoInactivePage[];
}
export interface SeoOpportunitiesReport {
  from: string; to: string; previousFrom: string; previousTo: string; thresholds: SeoThresholds; sources: SeoSourceReport[];
}
export type SeoTaskKind = 'quickWin' | 'risingQuery' | 'decayingPage' | 'inactivePage' | 'competingPages' | 'weakLanding';
export type SeoTaskStatus = 'open' | 'snoozed' | 'dismissed' | 'completed';
export type SeoTaskAction = 'snooze' | 'dismiss' | 'complete' | 'reopen';
export interface SeoTask {
  id: string; source: 'google' | 'bing'; kind: SeoTaskKind; subject: string; status: SeoTaskStatus;
  snoozedUntil: string | null; potentialClicks: number; recommendedAction: string;
  supportingQueries: string[]; supportingPages: string[]; evidence: Record<string, unknown>;
  occurrences: number; firstPeriodTo: string; lastPeriodFrom: string; lastPeriodTo: string;
  completedAt: string | null; createdAt: string; updatedAt: string;
}
export interface SeoTaskWindow {
  from: string; to: string; days: number; coveredDays: number; clicks: number | null; impressions: number | null;
  clicksPerDay: number | null; impressionsPerDay: number | null; ctr: number | null; position: number | null;
}
export interface SeoTaskFollowUp {
  status: 'measured' | 'pending' | 'insufficientData'; windowDays: number; minCoverage: number;
  before: SeoTaskWindow; after: SeoTaskWindow;
  change: { clicksPerDay: number; clicksPerDayRatio: number | null; impressionsPerDay: number; position: number | null } | null;
  interpretation: 'observational'; note: string;
}
export interface SeoTaskEvent {
  action: 'created' | 'detected' | 'recurred' | 'snoozed' | 'dismissed' | 'completed' | 'reopened';
  note: string | null; periodFrom: string | null; periodTo: string | null; potentialClicks: number | null; createdAt: string;
}
export interface SeoTaskDetail extends SeoTask { history: SeoTaskEvent[]; followUp: SeoTaskFollowUp | null }
export interface SeoTaskList { tasks: SeoTask[]; canEdit?: boolean; from?: string; to?: string; detected?: number }
export interface LandingCheck {
  evaluated: boolean;
  reason?: 'notConnected' | 'noData' | 'noOrganicLandings' | 'insufficientDays' | 'insufficientConversions';
}
export interface ClickEstimate { incrementalClicks: number; assumedPosition: number; assumedCtr: number; method: string }
export interface CompetingQuery {
  query: string; impressions: number; clicks: number; primaryPage: string;
  pages: { page: string; clicks: number; impressions: number; ctr: number; position: number | null; share: number }[];
  estimate: ClickEstimate;
}
export interface WeakLanding {
  query: string; page: string; clicks: number; impressions: number; ctr: number; position: number; expectedCtr: number;
  queryTermsInPath: boolean; reasons: ('ctrBelowExpected' | 'queryTermsNotInPath')[]; estimate: ClickEstimate;
}
export interface ValuableLanding {
  path: string; attribution: 'sameSessionGoalCompletion'; organicSessions: number; convertingSessions: number;
  conversionRate: number; lift: number; searchClicks: number | null; searchImpressions: number | null;
  topQueries: { query: string; clicks: number; impressions: number }[] | null;
}
export interface LandingCorrelation {
  page: string; kind: 'aggregateCorrelation'; days: number; searchClicks: number; siteConversions: number; coefficient: number;
}
/** Sessions attributed to a source by each session's first page view. */
export interface AiSourceTotals {
  sessions: number;
  priorSessions: number;
  /** (sessions − prior) / prior; null when the prior period had none. */
  growth: number | null;
  pageViews: number;
  conversions: number;
  conversionRate: number | null;
  revenue: number;
  /** Sessions credited by utm_source alone because the referrer was stripped. */
  taggedWithoutReferrer: number;
}
export interface AiPage { path: string; sessions: number; conversions: number; revenue: number }
export interface AiPlatformVisibility {
  platform: string;
  referrals: AiSourceTotals;
  crawls: { search: number; training: number; agent: number; total: number; prior: number; attributable: boolean };
  referralsPerThousandCrawls: number | null;
  frequentCrawlsFewReferrals: boolean;
  topPages: AiPage[];
  crawledPages: { path: string; crawls: number }[];
}
export type RevenueChannel = 'ai' | 'search' | 'direct' | 'other' | 'unknown';
export interface RevenueChannelRow {
  channel: RevenueChannel;
  /** Null for the unknown channel, which has no sessions. */
  visitors: number | null;
  customers: number;
  conversions: number;
  grossRevenue: number;
  refunds: number;
  netRevenue: number;
  revenuePerVisitor: number | null;
}
export interface RevenueCurrencyReport {
  currency: string;
  channels: RevenueChannelRow[];
  total: Omit<RevenueChannelRow, 'channel'>;
  events: { eventName: string; goal: string | null; conversions: number; netRevenue: number }[];
}
export interface RevenueAttributionReport {
  from: string;
  to: string;
  enabled: boolean;
  /** Whether the caller may change the opt-in (viewers may not). */
  canEdit: boolean;
  visitors: number;
  currencies: string[];
  byCurrency: RevenueCurrencyReport[];
  limits: string[];
}
/** Billing providers with an opt-in, receive-only revenue adapter. */
export type RevenueProvider = 'stripe' | 'paddle' | 'lemonsqueezy' | 'revenuecat';
/** Setup status of an opt-in provider revenue adapter. The secret is never returned. */
export interface ProviderRevenueStatus {
  connected: boolean;
  canEdit: boolean;
  /** False until the endpoint secret is pasted; events are refused until then. */
  secretConfigured?: boolean;
  liveMode?: boolean;
  /** Path on the API origin to paste into the provider as the webhook endpoint. */
  webhookPath?: string;
  events?: string[];
  connectedAt?: string;
  lastEventAt?: string | null;
  lastEventType?: string | null;
  lastStatus?: 'recorded' | 'duplicate' | 'deferred' | 'ignored' | 'rejected' | null;
  lastError?: string | null;
  pendingRefunds?: number;
}
export type StripeRevenueStatus = ProviderRevenueStatus;
export type WebVitalMetric = 'LCP' | 'INP' | 'CLS';
export type WebVitalRating = 'good' | 'needs-improvement' | 'poor';
export interface WebVitalSummary {
  metric: WebVitalMetric;
  samples: number;
  /** Milliseconds for LCP and INP, unitless for CLS; null below `minSamples`. */
  p75: number | null;
  rating: WebVitalRating | null;
  sufficient: boolean;
}
export interface WebVitalsBreakdown { pageViews: number; coverage: number | null; metrics: WebVitalSummary[] }
export interface WebVitalsFilter { device?: string | null; path?: string | null }
export interface WebVitalsReport {
  from: string;
  to: string;
  device: string | null;
  path: string | null;
  minSamples: number;
  pageViews: number;
  /** Share (0–1) of page views that reported vitals; null when none did. */
  coverage: number | null;
  metrics: WebVitalSummary[];
  devices: (WebVitalsBreakdown & { device: string })[];
  pages: (WebVitalsBreakdown & { path: string })[];
  trend: { date: string; metrics: WebVitalSummary[] }[];
}
export type HeatmapViewport = 'mobile' | 'tablet' | 'desktop' | 'wide';
export interface HeatmapFilter { path?: string | null; viewport?: HeatmapViewport | null }
/** Aggregate bins of one enabled page. Counts are sampled page views, rounded down to a multiple of `minCount`. */
export interface HeatmapReport {
  from: string;
  to: string;
  /** Enabled pages; empty while heatmaps are off. */
  pages: string[];
  path: string | null;
  viewport: HeatmapViewport;
  viewports: { viewport: HeatmapViewport; views: number | null }[];
  columns: number;
  rows: number;
  minViews: number;
  minCount: number;
  retentionDays: number;
  sufficient: boolean;
  /** Null below `minViews`. */
  views: number | null;
  clicks: { row: number; column: number; views: number }[];
  /** Some clicked cells had fewer than `minCount` views. */
  clicksWithheld: boolean;
  /** Views that saw each row; null means withheld, never zero. */
  scroll: { row: number; views: number | null }[];
}
/** `insufficient` means too few eligible visitors; `incomplete` means the UTC day has not ended. */
export type RetentionStatus = 'available' | 'insufficient' | 'incomplete' | 'unavailable';
export interface RetentionCell {
  key: string;
  status: RetentionStatus;
  /** Visitors whose whole window was observable; null unless the day is complete. */
  eligible: number | null;
  /** Null unless `available`: a withheld count is never zero. */
  returned: number | null;
  rate: number | null;
}
export interface RetentionCohort {
  /** UTC day. */
  date: string;
  status: 'complete' | 'incomplete' | 'unavailable';
  reason: 'in-progress' | 'retention' | null;
  visitors: number | null;
  intervals: RetentionCell[];
}
export interface RetentionCohortsReport {
  from: string;
  to: string;
  timezone: 'UTC';
  minEligible: number;
  inactivityMinutes: number;
  intervals: { key: string; startMinutes: number; endMinutes: number }[];
  /** Every complete day in the range, pooled. */
  summary: RetentionCell[];
  cohorts: RetentionCohort[];
  /** Retention across days, which daily identifier rotation makes unmeasurable. */
  longTerm: { key: 'next-day' | 'next-week' | 'next-month'; status: 'unavailable'; reason: 'identifier-rotation' }[];
}
export interface AiVisibilityReport {
  from: string;
  to: string;
  platforms: AiPlatformVisibility[];
  search: (AiSourceTotals & { name: string; topPages: AiPage[] })[];
  searchCrawls: Record<string, number>;
  sources: (AiSourceTotals & { kind: 'ai' | 'search' | 'direct' | 'other'; topPages: AiPage[] })[];
  revenueCurrencies: string[];
  hasUnknownCurrency: boolean;
  unknowns: {
    unattributedAiCrawls: { name: string; crawls: number }[];
    otherAiReferralSessions: number;
    directSessions: number;
    directDeepLinkSessions: number;
    otherReferralSessions: number;
  };
  thresholds: { minCrawls: number; crawlsPerReferral: number };
  limits: string[];
}

export interface SearchLandingsReport {
  from: string; to: string; connected: boolean;
  thresholds: {
    minQueryImpressions: number; minCompetitorShare: number; weakCtrRatio: number; maxWeakPosition: number;
    minSessions: number; minConversions: number; minPageClicks: number; minCorrelationDays: number; limit: number;
  };
  assumptions: { ctrCurve: number[]; ctrCurveNote: string; attribution: string; correlation: string };
  baselineConversionRate: number | null;
  checks: Record<'competingPages' | 'weakLandings' | 'valuableLandings' | 'correlations', LandingCheck>;
  suppressed: { valuableLandings: number; correlations: number };
  competingPages: CompetingQuery[]; weakLandings: WeakLanding[]; valuableLandings: ValuableLanding[]; correlations: LandingCorrelation[];
}
export interface ReportSubscription {
  id: string; siteId: string; name: string; webhookUrl: string; frequency: 'daily' | 'weekly';
  anomalyOnly: boolean; enabled: boolean; nextRunAt: string; lastSentAt?: string | null;
  lastStatus?: 'success' | 'error' | 'skipped' | null; lastError?: string | null; createdAt: string;
  signingSecret?: string;
}

export class ApiError extends Error {
  constructor(public status: number, message: string, public code?: string) { super(message); this.name = 'ApiError'; }
}

type Fetcher = typeof fetch;
interface WireSite extends Omit<Site, 'writeKey' | 'serverWriteKey' | 'antiAdblockServer' | 'antiAdblockJsPath' | 'antiAdblockBeaconPath'> { write_key?: string; writeKey?: string; server_write_key?: string; serverWriteKey?: string; antiAdblockServer?: AntiAdblockServer; anti_adblock_server?: AntiAdblockServer; antiAdblockJsPath?: string; anti_adblock_js_path?: string; antiAdblockBeaconPath?: string; anti_adblock_beacon_path?: string }
interface WireMetric { current: number; previous: number; change_percent?: number | null }
interface WireOverview {
  views: WireMetric;
  visitors: WireMetric;
  sessions: WireMetric;
  events: WireMetric;
  currentOnline?: number;
  current_online?: number;
  bounceRate?: number;
  bounce_rate?: number;
  avgDurationSeconds?: number;
  avg_duration_seconds?: number;
  trend?: TrendPoint[];
  hourly?: HourPoint[];
}
interface WireSiteSummary {
  siteId: string;
  views: number;
  visitors: WireMetric;
  currentOnline: number;
  bounceRate: number;
  avgDurationSeconds: number;
  trend: TrendPoint[];
  hourly?: HourTotal[];
  revenue?: SiteRevenue[];
}
interface WireReportRow { value: string; views: number; visitors: number }
interface WireGoal { id: string; name: string; eventName?: string; event_name?: string; pathPattern?: string; path_pattern?: string; conversions?: number; conversionRate?: number; conversion_rate?: number }
const dateFormatCache = new Map<string, Intl.DateTimeFormat>();
/** Today's calendar date in `timeZone` (the viewer's zone when omitted), as YYYY-MM-DD. */
export function localDate(now: Date, timeZone?: string) {
  const key = timeZone ?? '__local__';
  let format = dateFormatCache.get(key);
  if (!format) {
    try { format = new Intl.DateTimeFormat('en-US', { timeZone, year: 'numeric', month: '2-digit', day: '2-digit' }); }
    catch { format = new Intl.DateTimeFormat('en-US', { year: 'numeric', month: '2-digit', day: '2-digit' }); }
    dateFormatCache.set(key, format);
  }
  let year = '';
  let month = '';
  let day = '';
  for (const item of format.formatToParts(now)) {
    if (item.type === 'year') year = item.value;
    else if (item.type === 'month') month = item.value;
    else if (item.type === 'day') day = item.value;
  }
  return `${year}-${month}-${day}`;
}
/** The inclusive dates a period covers in the site's zone, which is how the API reads dates. */
export function dates(period: Period, timeZone?: string, now = new Date()) {
  return periodDates(period, localDate(now, timeZone));
}
function dateQuery(period: Period, timeZone?: string) { const range = dates(period, timeZone); return `from=${range.from}&to=${range.to}`; }
function normalizeSite(site: WireSite): Site { return { ...site, writeKey: site.writeKey ?? site.write_key ?? '', serverWriteKey: site.serverWriteKey ?? site.server_write_key, antiAdblockServer: site.antiAdblockServer ?? site.anti_adblock_server ?? 'caddy', antiAdblockJsPath: site.antiAdblockJsPath ?? site.anti_adblock_js_path ?? '/slimlytics.js', antiAdblockBeaconPath: site.antiAdblockBeaconPath ?? site.anti_adblock_beacon_path ?? '/slimlytics-event' }; }
const trend = Array.from({ length: 28 }, (_, index) => ({ date: new Date(Date.now() - (27 - index) * 864e5).toISOString().slice(0, 10), visitors: 84 + ((index * 17) % 71), pageViews: 151 + ((index * 29) % 129) }));
const baseOverview: Overview = { visitors: 3421, sessions: 3892, pageViews: 8754, bounceRate: 38.4, avgDuration: 164, change: 12.8, currentOnline: 14, trend };
export const demoSites: Site[] = [
  { id: 'northstar', name: 'Northstar Docs', domain: 'docs.northstar.dev', writeKey: 'wk_demo_docs', serverWriteKey: 'swk_demo_docs', antiAdblockServer: 'caddy', antiAdblockJsPath: '/a4f20197c631.js', antiAdblockBeaconPath: '/39dab7e081b2', overview: baseOverview },
  { id: 'journal', name: 'Field Journal', domain: 'journal.example.com', writeKey: 'wk_demo_journal', serverWriteKey: 'swk_demo_journal', antiAdblockServer: 'nginx', antiAdblockJsPath: '/b72d91a0f442.js', antiAdblockBeaconPath: '/41f8c02be992', overview: { ...baseOverview, visitors: 1886, pageViews: 5102, currentOnline: 6, change: 4.2 } },
  { id: 'store', name: 'Little Supply Co.', domain: 'shop.example.com', writeKey: 'wk_demo_shop', serverWriteKey: 'swk_demo_shop', antiAdblockServer: 'apache', antiAdblockJsPath: '/c03385e781a9.js', antiAdblockBeaconPath: '/62dea9430bc1', overview: { ...baseOverview, visitors: 956, pageViews: 2901, currentOnline: 2, change: -3.7 } }
];

const reportLabels: Record<string, string[]> = {
  pages: ['/docs/getting-started', '/', '/pricing', '/blog/privacy-first-analytics', '/integrations'],
  referrers: ['Google', 'Direct / none', 'github.com', 'Bing', 'newsletter'],
  countries: ['United States', 'Germany', 'United Kingdom', 'Canada', 'Japan'],
  regions: ['Colorado', 'California', 'New York', 'Ontario', 'Bavaria'],
  cities: ['Denver', 'San Francisco', 'New York', 'Toronto', 'Munich'],
  devices: ['Desktop · Chrome', 'Mobile · Safari', 'Desktop · Firefox', 'Mobile · Chrome', 'Tablet · Safari'],
  browsers: ['Chrome', 'Safari', 'Firefox', 'Edge', 'Brave'],
  'operating-systems': ['Windows', 'Mac OSX', 'iOS', 'Android', 'Linux'],
  campaigns: ['spring_launch / email', 'docs_sidebar / referral', 'brand / search', 'july_digest / email', '(not set)']
};
const searchConsoleLabels: Record<Exclude<SearchConsoleDimension, 'date'>, string[]> = {
  query: ['privacy friendly analytics', 'cookieless analytics', 'google analytics alternative', 'self hosted analytics', 'gdpr analytics'],
  page: ['https://docs.northstar.dev/', 'https://docs.northstar.dev/guides/install', 'https://docs.northstar.dev/pricing', 'https://docs.northstar.dev/blog/cookieless'],
  country: ['usa', 'gbr', 'deu', 'can', 'fra'],
  device: ['DESKTOP', 'MOBILE', 'TABLET']
};
const demoSearchRow = (value: string, i: number, scale = 1): SearchConsoleRow => {
  const impressions = Math.round((4200 - i * 640) * scale);
  const clicks = Math.round(impressions * (0.062 - i * 0.008));
  return { value, clicks, impressions, ctr: clicks / impressions, position: 3.4 + i * 2.1 };
};
const demoSearchConsole = (dimension: SearchConsoleDimension, days: number): SearchConsoleRow[] =>
  dimension === 'date'
    ? Array.from({ length: days }, (_, i) =>
        demoSearchRow(new Date(Date.now() - (days - 1 - i) * 864e5).toISOString().slice(0, 10), 0, 0.03 + ((i * 7) % 11) / 400))
    : searchConsoleLabels[dimension].map((label, i) => demoSearchRow(label, i));
export const demoReport = (type: string): ReportRow[] => (reportLabels[type] ?? []).map((label, i) => ({ label, value: 1420 - i * 219, secondary: `${Math.max(5, 38 - i * 6)}%`, change: i % 2 ? -2.1 : 8.4 }));

export interface ExcludedTraffic { total: number; byReason: { reason: string; events: number }[] }

export class ApiClient {
  private token = '';
  private base: string;
  private store?: SessionStore;
  private refreshing?: Promise<boolean>;
  // Bumped on sign-out so a sign-in response that arrives afterwards is discarded.
  private generation = 0;
  constructor(base = '/api', private fetcher: Fetcher = fetch, private demo = false) {
    this.base = base.replace(/\/$/, '');
    // Native browser fetch rejects an ApiClient as its receiver.
    this.fetcher = fetcher.bind(globalThis);
  }
  onUnauthorized?: () => void;
  /** Origin that serves the API, for showing absolute webhook URLs. */
  get apiOrigin() { return new URL(this.base || '/', globalThis.location?.href ?? 'http://localhost').origin; }
  setToken(token: string) { this.token = token; }
  /** Keeps the session in `store` and refreshes expired access tokens transparently. */
  useSession(store: SessionStore) {
    this.store = store;
    this.token = store.load().token;
  }
  get accessToken() { return this.token; }
  /** Stores a new sign-in, serialized with refresh and sign-out. */
  private async adopt(response: AuthResponse, generation: number) {
    const token = response.accessToken ?? response.token ?? '';
    const refreshToken = response.refreshToken;
    if (!token || !refreshToken || !this.store) {
      if (token) this.token = token;
      return response;
    }
    await withSessionLock(async () => {
      if (generation !== this.generation) {
        // Signed out while this sign-in was in flight: end the session it just created.
        await this.revokeByRefreshToken(refreshToken);
        throw new ApiError(401, 'You signed out before sign-in finished.');
      }
      this.store!.save({ token, refreshToken });
      this.token = token;
    });
    return response;
  }
  /** Best-effort server sign-out of a session nobody will use. */
  private async revokeByRefreshToken(refreshToken: string) {
    try {
      await this.fetcher(`${this.base}/auth/logout`, {
        method: 'POST',
        headers: { accept: 'application/json', 'content-type': 'application/json' },
        body: JSON.stringify({ refreshToken })
      });
    } catch { /* it expires on its own */ }
  }
  /**
   * Forgets this client's rejected session. Shared storage is cleared only if it still holds
   * that session, so a stale tab never signs out an account another tab signed in to.
   */
  forgetSession() {
    const stored = this.store?.load();
    if (stored && (!stored.token || stored.token === this.token)) this.store!.clear();
    this.token = '';
  }
  /**
   * Gets a new access token after `failedToken` was rejected. Resolves false when the
   * session is over (signed out, revoked, or expired); throws on network or server errors
   * so a flaky connection never signs anyone out.
   */
  refreshSession(failedToken = this.token): Promise<boolean> {
    if (!this.store || this.demo) return Promise.resolve(false);
    this.refreshing ??= withSessionLock(() => this.exchangeRefreshToken(failedToken)).finally(() => {
      this.refreshing = undefined;
    });
    return this.refreshing;
  }
  private async exchangeRefreshToken(failedToken: string) {
    const store = this.store!;
    const current = store.load();
    if (current.token && current.token !== failedToken) {
      // Another tab changed the session while this one waited. Adopt it only if it is the
      // same account; otherwise this tab is stale and must not act as someone else.
      const subject = tokenSubject(failedToken);
      if (!subject || subject !== tokenSubject(current.token)) return false;
      this.token = current.token;
      return true;
    }
    if (!current.refreshToken) return false;
    const response = await this.fetcher(`${this.base}/auth/refresh`, {
      method: 'POST',
      headers: { accept: 'application/json', 'content-type': 'application/json' },
      body: JSON.stringify({ refreshToken: current.refreshToken })
    });
    if (response.status === 400 || response.status === 401) {
      // Without Web Locks another tab may have just won this rotation (a benign race the
      // server refuses without revoking); give its result a moment to land and adopt it.
      if (!sessionLocks() && sessionTiming.settleMs > 0) {
        await new Promise((resolve) => setTimeout(resolve, sessionTiming.settleMs));
        const settled = store.load();
        const subject = tokenSubject(failedToken);
        if (settled.refreshToken && settled.refreshToken !== current.refreshToken) {
          if (!subject || subject !== tokenSubject(settled.token)) return false;
          this.token = settled.token;
          return true;
        }
      }
      if (store.load().refreshToken === current.refreshToken) store.clear();
      return false;
    }
    if (!response.ok) throw new ApiError(response.status, `Could not refresh your session (${response.status})`);
    const tokens = await response.json() as SessionTokens;
    // Storage changed underneath (e.g. a tab without the lock): never overwrite it.
    if (store.load().refreshToken !== current.refreshToken) {
      await this.revokeByRefreshToken(tokens.refreshToken);
      return false;
    }
    store.save({ token: tokens.token, refreshToken: tokens.refreshToken });
    this.token = tokens.token;
    return true;
  }
  // `attempts` counts refreshes for this request: a token adopted from another tab may itself
  // have expired, so one more refresh is allowed before the session counts as over.
  private async request<T>(path: string, init: RequestInit = {}, fallback?: () => T, attempts = 0): Promise<T> {
    const sent = this.token;
    const headers: Record<string, string> = { accept: 'application/json', ...(init.body ? { 'content-type': 'application/json' } : {}), ...(sent ? { authorization: `Bearer ${sent}` } : {}), ...(init.headers as Record<string, string> ?? {}) };
    try {
      const response = await this.fetcher(`${this.base}${path}`, { ...init, headers });
      if (!response.ok) {
        if (response.status === 401 && sent && !this.demo && !sessionlessPaths.some((prefix) => path.startsWith(prefix))) {
          if (attempts < 2 && await this.refreshSession(sent)) return this.request(path, init, fallback, attempts + 1);
          this.onUnauthorized?.();
        }
        let message = `Request failed (${response.status})`;
        let code: string | undefined;
        try {
          const body = await response.json() as { message?: string; error?: string | { message?: string; code?: string } };
          message = body.message ?? (typeof body.error === 'string' ? body.error : body.error?.message) ?? message;
          code = typeof body.error === 'object' ? body.error?.code : undefined;
        } catch { /* non-JSON */ }
        throw new ApiError(response.status, message, code);
      }
      if (response.status === 204) return undefined as T;
      return await response.json() as T;
    } catch (error) {
      if (error instanceof ApiError || !this.demo || !fallback) throw error;
      return structuredClone(fallback());
    }
  }
  billing() { return this.request<BillingStatus>('/billing', {}, () => ({ enabled: false })); }
  billingCheckout(plan: string, interval: 'month' | 'year' = 'month') { return this.request<{ url: string; portal: boolean }>('/billing/checkout', { method: 'POST', body: JSON.stringify({ plan, interval }) }); }
  billingPortal() { return this.request<{ url: string }>('/billing/portal', { method: 'POST' }); }
  async register(email: string, password: string, name = '') {
    const generation = this.generation;
    return this.adopt(await this.request<AuthResponse>('/auth/register', { method: 'POST', body: JSON.stringify({ email, password, name }) }), generation);
  }
  async login(email: string, password: string) {
    const generation = this.generation;
    return this.adopt(await this.request<AuthResponse>('/auth/login', { method: 'POST', body: JSON.stringify({ email, password }) }, () => ({ accessToken: 'demo', user: { id: 'demo', email } })), generation);
  }
  /** Ends this session on the server, then forgets it locally even if the server is unreachable. */
  async logout() {
    this.generation += 1;
    // Under the session lock, so any refresh in flight (here or in another tab) finishes
    // first and the session it renewed is the one revoked.
    await withSessionLock(async () => {
      const stored = this.store?.load();
      // Storage holding a different account belongs to another tab: leave it alone and
      // revoke only this client's own session.
      const subject = tokenSubject(this.token);
      const mine = !!stored && (!this.token || stored.token === this.token || (!!subject && tokenSubject(stored.token) === subject));
      const token = mine ? stored!.token || this.token : this.token;
      const refreshToken = mine ? stored!.refreshToken : '';
      try {
        if ((token || refreshToken) && !this.demo)
          await this.fetcher(`${this.base}/auth/logout`, {
            method: 'POST',
            headers: {
              accept: 'application/json',
              'content-type': 'application/json',
              ...(token ? { authorization: `Bearer ${token}` } : {})
            },
            body: JSON.stringify(refreshToken ? { refreshToken } : {})
          });
      } catch { /* already signed out */ } finally {
        if (mine) this.store?.clear();
        this.token = '';
      }
    });
  }
  /** Site timezones seen in API responses, so date ranges follow each site's calendar. */
  private zones = new Map<string, string>();
  private remember(site: Site) { if (site.timezone) this.zones.set(site.id, site.timezone); return site; }
  private zone(id: string) { return this.zones.get(id); }
  me() { return this.request<User>('/auth/me'); }
  startPasskeySignIn() { return this.request<WebAuthnChallenge>('/auth/passkey/start', { method: 'POST' }); }
  async finishPasskeySignIn(challengeId: string, credential: unknown) {
    const generation = this.generation;
    return this.adopt(await this.request<AuthResponse>('/auth/passkey/finish', { method: 'POST', body: JSON.stringify({ challengeId, credential }) }), generation);
  }
  startStepUp() { return this.request<WebAuthnChallenge>('/auth/mfa/start', { method: 'POST' }); }
  finishStepUp(challengeId: string, credential: unknown) { return this.request<void>('/auth/mfa/finish', { method: 'POST', body: JSON.stringify({ challengeId, credential }) }); }
  accountSessions() { return this.request<AccountSession[]>('/account/sessions'); }
  revokeAccountSession(id: string) { return this.request<void>(`/account/sessions/${id}`, { method: 'DELETE' }); }
  passkeys() { return this.request<PasskeySummary[]>('/account/passkeys'); }
  startPasskeyRegistration(currentPassword?: string) { return this.request<WebAuthnChallenge>('/account/passkeys/register/start', { method: 'POST', body: JSON.stringify(currentPassword ? { currentPassword } : {}) }); }
  finishPasskeyRegistration(challengeId: string, name: string, credential: unknown) { return this.request<PasskeySummary>('/account/passkeys/register/finish', { method: 'POST', body: JSON.stringify({ challengeId, name, credential }) }); }
  deletePasskey(id: string) { return this.request<void>(`/account/passkeys/${id}`, { method: 'DELETE' }); }
  adminOverview() { return this.request<AdminOverview>('/admin/overview'); }
  adminUsers(query = '', offset = 0, limit = 50) { return this.request<{ users: AdminUser[]; total: number }>(`/admin/users?${new URLSearchParams({ q: query, offset: String(offset), limit: String(limit) })}`); }
  adminUser(id: string) { return this.request<AdminUserDetail>(`/admin/users/${id}`); }
  adminUserAction(id: string, action: 'disable' | 'enable' | 'revoke-sessions') { return this.request<void>(`/admin/users/${id}/${action}`, { method: 'POST' }); }
  adminDeleteUser(id: string, confirmEmail: string) { return this.request<void>(`/admin/users/${id}`, { method: 'DELETE', body: JSON.stringify({ confirmEmail }) }); }
  adminAudit(limit = 100) { return this.request<AdminAuditEntry[]>(`/admin/audit?limit=${limit}`); }
  async sites() { return (await this.request<WireSite[]>('/sites', {}, () => demoSites)).map((site) => this.remember(normalizeSite(site))); }
  async site(id: string) { return this.remember(normalizeSite(await this.request<WireSite>(`/sites/${id}`, {}, () => demoSites.find((site) => site.id === id) ?? demoSites[0]))); }
  async createSite(site: Pick<Site, 'name' | 'domain'> & { allowedOrigins?: string[] }) {
    return this.remember(normalizeSite(await this.request<WireSite>('/sites', { method: 'POST', body: JSON.stringify({ ...site, timezone: 'UTC', retentionDays: 365 }) }, () => ({ ...site, id: crypto.randomUUID(), writeKey: `wk_demo_${Date.now()}`, timezone: 'UTC' }))));
  }
  async updateSite(id: string, site: Partial<Site>) { return this.remember(normalizeSite(await this.request<WireSite>(`/sites/${id}`, { method: 'PUT', body: JSON.stringify(site) }, () => ({ ...demoSites[0], ...site, id })))); }
  async updateExcludedPaths(id: string, paths: string[]) { return this.remember(normalizeSite(await this.request<WireSite>(`/sites/${id}/excluded-paths`, { method: 'PUT', body: JSON.stringify({ paths }) }, () => ({ ...demoSites[0], id, excludedPaths: paths })))); }
  /** Replaces the pages with heatmaps; pages left out lose their collected data. */
  async updateHeatmapPages(id: string, paths: string[]) { return this.remember(normalizeSite(await this.request<WireSite>(`/sites/${id}/heatmap-pages`, { method: 'PUT', body: JSON.stringify({ paths }) }, () => ({ ...demoSites[0], id, heatmapPaths: paths })))); }
  async updateInternalDomains(id: string, domains: string[]) { return this.remember(normalizeSite(await this.request<WireSite>(`/sites/${id}/internal-domains`, { method: 'PUT', body: JSON.stringify({ domains }) }, () => ({ ...demoSites[0], id, internalDomains: domains })))); }
  async updateSiteIcon(id: string, settings: SiteIconSettings) { return normalizeSite(await this.request<WireSite>(`/sites/${id}/icon`, { method: 'PUT', body: JSON.stringify(settings) }, () => ({ ...demoSites[0], id, iconMode: settings.mode, iconBackground: settings.background || null, iconBackgroundEnd: settings.backgroundEnd || null, iconForeground: settings.foreground || null }))); }
  async updateAntiAdblock(id: string, settings: AntiAdblockSettings) { return normalizeSite(await this.request<WireSite>(`/sites/${id}/anti-adblock`, { method: 'PUT', body: JSON.stringify(settings) }, () => ({ ...demoSites[0], id, antiAdblockServer: settings.serverType, antiAdblockJsPath: settings.jsPath, antiAdblockBeaconPath: settings.beaconPath }))); }
  siteKeys(id: string) { return this.request<{ writeKey: string; serverWriteKey: string; proxyKey: string }>(`/sites/${id}/keys`, { method: 'POST' }); }
  rotateProxyKey(id: string) { return this.request<{ proxyKey: string }>(`/sites/${id}/rotate-proxy-key`, { method: 'POST' }); }
  rotateServerKey(id: string) { return this.request<{ serverWriteKey: string }>(`/sites/${id}/rotate-server-key`, { method: 'POST' }); }
  collectionHealth(id: string) { return this.request<CollectionHealth>(`/sites/${id}/collection-health`, {}, () => ({ acceptedTotal: 0, rejectedTotal: 0 })); }
  /** Fetches a page on the site's own domain server-side and diagnoses the tracker installation. */
  installationCheck(id: string, path?: string) {
    return this.request<InstallationReport>(`/sites/${id}/installation-check`, { method: 'POST', body: JSON.stringify(path ? { path } : {}) });
  }
  deleteSite(id: string) { return this.request<void>(`/sites/${id}`, { method: 'DELETE' }, () => undefined); }
  /** The caller's own pins and groups; never shared with other members of a site. */
  portfolio() { return this.request<Portfolio>('/portfolio', {}, () => structuredClone(EMPTY_PORTFOLIO)); }
  /** Ranked problems and opportunities across every site the caller can see. */
  attention(days: AttentionDays, sort: AttentionSort) {
    return this.request<AttentionReport>(`/portfolio/attention?days=${days}&sort=${sort}`, {}, () => ({ ...structuredClone(EMPTY_ATTENTION), days, sort }));
  }
  /** The caller's own alert rules for a site; every kind is listed, disabled until opted in. */
  alertRules(siteId: string) { return this.request<AlertRuleList>(`/sites/${encodeURIComponent(siteId)}/alerts`, {}, () => ({ siteId, canUseWebhook: false, rules: [] })); }
  saveAlertRule(siteId: string, kind: AlertKind, input: AlertRuleInput) {
    return this.request<AlertRule>(`/sites/${encodeURIComponent(siteId)}/alerts/${kind}`, { method: 'PUT', body: JSON.stringify(input) });
  }
  notifications(limit = 50) { return this.request<NotificationList>(`/account/notifications?limit=${limit}`, {}, () => ({ notifications: [], unread: 0 })); }
  retryNotification(id: string) { return this.request<AlertNotification>(`/account/notifications/${encodeURIComponent(id)}/retry`, { method: 'POST' }); }
  readNotification(id: string) { return this.request<AlertNotification>(`/account/notifications/${encodeURIComponent(id)}/read`, { method: 'POST' }); }
  /** Personal API keys for agents. Secrets are returned only by createAgentKey, once. */
  agentKeys() { return this.request<AgentKey[]>('/account/tokens', {}, () => []); }
  createAgentKey(input: AgentKeyInput) {
    return this.request<AgentKeyCreated>('/account/tokens', { method: 'POST', body: JSON.stringify(input) });
  }
  async revokeAgentKey(id: string) { await this.request<unknown>(`/account/tokens/${encodeURIComponent(id)}`, { method: 'DELETE' }); }
  /** A key's recent calls: actions, sites and outcomes. Argument values are never returned. */
  agentKeyActivity(id: string) { return this.request<AgentKeyActivity>(`/account/tokens/${encodeURIComponent(id)}/activity`); }
  /** The caller's Slack, Discord, Telegram and webhook alert destinations. Credentials are write-only. */
  alertDestinations() { return this.request<DestinationList>('/account/alert-destinations', {}, () => ({ destinations: [], limit: 20 })); }
  createAlertDestination(input: DestinationInput) {
    return this.request<AlertDestination>('/account/alert-destinations', { method: 'POST', body: JSON.stringify(input) });
  }
  updateAlertDestination(id: string, input: DestinationInput) {
    return this.request<AlertDestination>(`/account/alert-destinations/${encodeURIComponent(id)}`, { method: 'PATCH', body: JSON.stringify(input) });
  }
  testAlertDestination(id: string) {
    return this.request<{ deliveryId: string; status: string }>(`/account/alert-destinations/${encodeURIComponent(id)}/test`, { method: 'POST' });
  }
  rotateAlertDestinationSecret(id: string) {
    return this.request<AlertDestination>(`/account/alert-destinations/${encodeURIComponent(id)}/rotate-secret`, { method: 'POST' });
  }
  revokeAlertDestination(id: string) {
    return this.request<AlertDestination>(`/account/alert-destinations/${encodeURIComponent(id)}/revoke`, { method: 'POST' });
  }
  deleteAlertDestination(id: string) {
    return this.request<void>(`/account/alert-destinations/${encodeURIComponent(id)}`, { method: 'DELETE' });
  }
  /** A site's read-only share links (owners and admins only). Tokens are returned once, on create. */
  shareLinks(siteId: string) { return this.request<ShareList>(`/sites/${encodeURIComponent(siteId)}/shares`, {}, () => ({ shares: [], limit: 50 })); }
  createShareLink(siteId: string, input: ShareInput) {
    return this.request<ShareLink>(`/sites/${encodeURIComponent(siteId)}/shares`, { method: 'POST', body: JSON.stringify(input) });
  }
  updateShareLink(siteId: string, id: string, input: Partial<Omit<ShareInput, 'kind' | 'password'>> & { password?: string | null }) {
    return this.request<ShareLink>(`/sites/${encodeURIComponent(siteId)}/shares/${encodeURIComponent(id)}`, { method: 'PATCH', body: JSON.stringify(input) });
  }
  revokeShareLink(siteId: string, id: string) {
    return this.request<ShareLink>(`/sites/${encodeURIComponent(siteId)}/shares/${encodeURIComponent(id)}/revoke`, { method: 'POST' });
  }
  /** The caller's daily briefing and weekly report settings and recent deliveries. */
  briefings() {
    return this.request<BriefingSettings>('/account/briefings', {}, () => ({ email: '', emailAvailable: false, emailVerified: false, aiAvailable: false, subscriptions: [], deliveries: [] }));
  }
  verifyBriefingEmail(code?: string) {
    return this.request<{ verified: boolean }>('/account/briefings/verification', { method: 'POST', body: JSON.stringify({ code }) });
  }
  saveBriefing(cadence: BriefingCadence, input: BriefingInput) {
    return this.request<BriefingSubscription>(`/account/briefings/${cadence}`, { method: 'PUT', body: JSON.stringify(input) });
  }
  previewBriefing(cadence: BriefingCadence) { return this.request<BriefingPreview>(`/account/briefings/${cadence}/preview`); }
  retryBriefing(id: string) { return this.request<{ id: string; status: BriefingDelivery['status'] }>(`/account/briefings/deliveries/${encodeURIComponent(id)}/retry`, { method: 'POST' }); }
  /** One-click unsubscribe from an email link; needs no session. */
  unsubscribeBriefing(token: string) {
    return this.request<{ unsubscribed: boolean; cadence: BriefingCadence }>(`/briefings/unsubscribe?token=${encodeURIComponent(token)}`, { method: 'POST' });
  }
  setFavorite(siteId: string, pinned: boolean) { return this.request<void>(`/sites/${siteId}/favorite`, { method: pinned ? 'PUT' : 'DELETE' }, () => undefined); }
  createPortfolioGroup(name: string, siteIds: string[]) { return this.request<PortfolioGroup>('/portfolios', { method: 'POST', body: JSON.stringify({ name, siteIds }) }); }
  updatePortfolioGroup(id: string, changes: { name?: string; siteIds?: string[] }) { return this.request<PortfolioGroup>(`/portfolios/${id}`, { method: 'PATCH', body: JSON.stringify(changes) }); }
  deletePortfolioGroup(id: string) { return this.request<void>(`/portfolios/${id}`, { method: 'DELETE' }); }
  /** White-label branding and client reports for one of the caller's portfolios (#161). */
  async portfolioBrand(id: string) { return (await this.request<{ brand: PortfolioBrand | null }>(`/portfolios/${encodeURIComponent(id)}/brand`)).brand; }
  savePortfolioBrand(id: string, input: BrandInput) { return this.request<PortfolioBrand>(`/portfolios/${encodeURIComponent(id)}/brand`, { method: 'PUT', body: JSON.stringify(input) }); }
  deletePortfolioBrand(id: string) { return this.request<void>(`/portfolios/${encodeURIComponent(id)}/brand`, { method: 'DELETE' }); }
  savePortfolioLogo(id: string, file: Blob) { return this.request<PortfolioBrand>(`/portfolios/${encodeURIComponent(id)}/brand/logo`, { method: 'PUT', body: file, headers: { 'content-type': file.type } }); }
  deletePortfolioLogo(id: string) { return this.request<PortfolioBrand>(`/portfolios/${encodeURIComponent(id)}/brand/logo`, { method: 'DELETE' }); }
  clientReports(id: string) { return this.request<ClientReportSettings>(`/portfolios/${encodeURIComponent(id)}/reports`); }
  saveClientReport(id: string, cadence: BriefingCadence, input: BriefingInput) { return this.request<BriefingSubscription>(`/portfolios/${encodeURIComponent(id)}/reports/${cadence}`, { method: 'PUT', body: JSON.stringify(input) }); }
  previewClientReport(id: string, cadence: BriefingCadence) { return this.request<ClientReportPreview>(`/portfolios/${encodeURIComponent(id)}/reports/${cadence}/preview`); }
  /** `traffic` widens the counts beyond people; only the overview, summaries, and dimension reports accept it. */
  async overview(id: string, range: DateRange = DEFAULT_RANGE, traffic: TrafficView = 'human'): Promise<Overview> {
    const wire = await this.request<WireOverview>(`/sites/${id}/overview?${dateQuery(range.period, this.zone(id))}&compare=${range.compare}${trafficQuery(traffic)}`, {}, () => ({
      views: { current: baseOverview.pageViews, previous: 0 },
      visitors: { current: baseOverview.visitors, previous: 0 },
      sessions: { current: baseOverview.sessions, previous: 0 },
      events: { current: 0, previous: 0 },
      currentOnline: baseOverview.currentOnline
    }));
    const change = wire.visitors.change_percent ?? wire.views.change_percent ?? 0;
    return {
      visitors: wire.visitors.current,
      previousVisitors: wire.visitors.previous,
      sessions: wire.sessions.current,
      pageViews: wire.views.current,
      bounceRate: wire.bounceRate ?? wire.bounce_rate ?? 0,
      avgDuration: wire.avgDurationSeconds ?? wire.avg_duration_seconds ?? 0,
      change,
      currentOnline: wire.currentOnline ?? wire.current_online ?? 0,
      trend: wire.trend ?? [],
      hourly: wire.hourly
    };
  }
  /** Overview cards for every site in one request, keyed by site ID; `sessions` is not included. */
  /** Pass the site list being loaded alongside, so ranges follow every current site's timezone. */
  async siteSummaries(range: DateRange = DEFAULT_RANGE, sites: Site[] | Promise<Site[]> = this.sites(), traffic: TrafficView = 'human'): Promise<Map<string, SiteOverview>> {
    // The API reads one date range in every site's own zone, so sites whose calendars differ
    // (e.g. a UTC site after 6 PM in Denver) each need the range ending on their own today.
    const queries = new Map<string, Set<string>>();
    const windows = new Map<string, { from: string; to: string }>();
    for (const site of await sites) {
      const span = dates(range.period, site.timezone);
      windows.set(site.id, span);
      const query = `from=${span.from}&to=${span.to}&compare=${range.compare}${trafficQuery(traffic)}`;
      queries.set(query, (queries.get(query) ?? new Set()).add(site.id));
    }
    if (queries.size === 0) queries.set(`${dateQuery(range.period)}&compare=${range.compare}${trafficQuery(traffic)}`, new Set());
    const all = queries.size === 1;
    const responses = await Promise.all([...queries].map(async ([query, ids]) => ({ ids, rows: await this.summaryRows(query) })));
    const rows = responses.flatMap(({ ids, rows }) => rows.filter((row) => all || ids.has(row.siteId)));
    return new Map(rows.map((row) => [row.siteId, {
      visitors: row.visitors.current,
      previousVisitors: row.visitors.previous,
      sessions: 0,
      pageViews: row.views,
      bounceRate: row.bounceRate,
      avgDuration: row.avgDurationSeconds,
      change: row.visitors.change_percent ?? 0,
      currentOnline: row.currentOnline,
      trend: row.trend,
      hourly: row.hourly,
      revenue: row.revenue ?? [],
      summaryDates: windows.get(row.siteId)
    }]));
  }
  private summaryRows(query: string) {
    return this.request<WireSiteSummary[]>(`/sites/summary?${query}`, {}, () =>
      demoSites.map((site) => {
        const demo = site.overview ?? baseOverview;
        const previous = Math.round(demo.visitors / (1 + demo.change / 100));
        return { siteId: site.id, views: demo.pageViews, visitors: { current: demo.visitors, previous, change_percent: demo.change }, currentOnline: demo.currentOnline, bounceRate: demo.bounceRate, avgDurationSeconds: demo.avgDuration, trend: demo.trend };
      })
    );
  }
  async report(id: string, type: string, period: Period = 28, traffic: TrafficView = 'human', focus?: string | null) {
    const filter = focus ? `&focus=${encodeURIComponent(focus)}` : '';
    const rows = await this.request<WireReportRow[]>(`/sites/${id}/reports/${type}?${dateQuery(period, this.zone(id))}${trafficQuery(traffic)}${filter}`, {}, () => []);
    return rows.map((row) => ({ label: row.value, value: row.views, visitors: row.visitors }));
  }
  /** Events bot heuristics left out of a range, by reason. */
  excludedTraffic(id: string, period: Period = 28) { return this.request<ExcludedTraffic>(`/sites/${id}/excluded-traffic?${dateQuery(period, this.zone(id))}`, {}, () => ({ total: 0, byReason: [] })); }
  journeys(id: string, period: Period = 28) { return this.request<Journey[]>(`/sites/${id}/insights/journeys?${dateQuery(period, this.zone(id))}`, {}, () => []); }
  attribution(id: string, period: Period = 28) { return this.request<Attribution[]>(`/sites/${id}/insights/attribution?${dateQuery(period, this.zone(id))}`, {}, () => []); }
  anomalies(id: string, period: Period = 28) { return this.request<Anomaly[]>(`/sites/${id}/insights/anomalies?${dateQuery(period, this.zone(id))}`, {}, () => []); }
  annotations(id: string, period: Period = 28) { return this.request<Annotation[]>(`/sites/${id}/annotations?${dateQuery(period, this.zone(id))}`, {}, () => []); }
  createAnnotation(id: string, annotation: Pick<Annotation, 'occurredOn' | 'label'>) { return this.request<Annotation>(`/sites/${id}/annotations`, { method: 'POST', body: JSON.stringify(annotation) }); }
  deleteAnnotation(id: string, annotationId: string) { return this.request<void>(`/sites/${id}/annotations/${annotationId}`, { method: 'DELETE' }); }
  funnels(id: string) { return this.request<Funnel[]>(`/sites/${id}/funnels`, {}, () => []); }
  createFunnel(id: string, funnel: Pick<Funnel, 'name' | 'steps'>) { return this.request<Funnel>(`/sites/${id}/funnels`, { method: 'POST', body: JSON.stringify(funnel) }); }
  deleteFunnel(id: string, funnelId: string) { return this.request<void>(`/sites/${id}/funnels/${funnelId}`, { method: 'DELETE' }); }
  funnelReport(id: string, funnelId: string, period: Period = 28) { return this.request<FunnelReport>(`/sites/${id}/funnels/${funnelId}/report?${dateQuery(period, this.zone(id))}`, {}, () => ({ id: funnelId, name: 'Funnel', ...dates(period, this.zone(id)), steps: [] })); }
  searchConsoleStatus(id: string) { return this.request<SearchConsoleStatus>(`/sites/${id}/integrations/search-console`, {}, () => ({ configured: true, connected: true, propertyUrl: 'sc-domain:docs.northstar.dev', lastSyncedAt: new Date().toISOString() })); }
  connectSearchConsole(id: string) { return this.request<{ authorizationUrl: string }>(`/sites/${id}/integrations/search-console/connect`, { method: 'POST' }); }
  disconnectSearchConsole(id: string) { return this.request<void>(`/sites/${id}/integrations/search-console`, { method: 'DELETE' }); }
  syncSearchConsole(id: string, period: Period = 28) { return this.request<{ status: string; rows: number }>(`/sites/${id}/integrations/search-console/sync?${dateQuery(period, this.zone(id))}`, { method: 'POST' }); }
  addSearchConsoleProperty(id: string) { return this.request<SearchConsoleProperty>(`/sites/${id}/integrations/search-console/property`, { method: 'POST' }); }
  verifySearchConsoleProperty(id: string) { return this.request<{ propertyUrl: string; verified: boolean }>(`/sites/${id}/integrations/search-console/property/verify`, { method: 'POST' }); }
  bingStatus(id: string) { return this.request<BingStatus>(`/sites/${id}/integrations/bing`, {}, () => ({ configured: true, connected: true, siteUrl: 'https://docs.northstar.dev/', lastSyncedAt: new Date().toISOString() })); }
  connectBing(id: string, apiKey: string) { return this.request<BingStatus>(`/sites/${id}/integrations/bing`, { method: 'POST', body: JSON.stringify({ apiKey }) }); }
  porkbunStatus() { return this.request<PorkbunStatus>('/account/integrations/porkbun', {}, () => ({ configured: true, connected: false })); }
  savePorkbun(apiKey: string, secretApiKey: string) { return this.request<PorkbunStatus>('/account/integrations/porkbun', { method: 'PUT', body: JSON.stringify({ apiKey, secretApiKey }) }); }
  deletePorkbun() { return this.request<void>('/account/integrations/porkbun', { method: 'DELETE' }); }
  startBingOAuth(id: string) { return this.request<{ authorizationUrl: string; state: string }>(`/sites/${id}/integrations/bing/oauth`, { method: 'POST' }); }
  completeBingOAuth(id: string, code: string, state: string) { return this.request<BingStatus>(`/sites/${id}/integrations/bing/oauth/complete`, { method: 'POST', body: JSON.stringify({ code, state }) }); }
  addBingSite(id: string) { return this.request<BingSiteSetup>(`/sites/${id}/integrations/bing/site`, { method: 'POST' }); }
  verifyBingSite(id: string) { return this.request<{ siteUrl: string; verified: boolean }>(`/sites/${id}/integrations/bing/site/verify`, { method: 'POST' }); }
  disconnectBing(id: string) { return this.request<void>(`/sites/${id}/integrations/bing`, { method: 'DELETE' }); }
  syncBing(id: string) { return this.request<{ status: string; rows: number }>(`/sites/${id}/integrations/bing/sync`, { method: 'POST' }); }
  bingReport(id: string, dimension: BingDimension = 'query', period: Period = 28) { return this.request<BingRow[]>(`/sites/${id}/reports/bing?${dateQuery(period, this.zone(id))}&dimension=${dimension}`, {}, () => demoSearchConsole(dimension, periodDays(period)).map((row) => { const impressions = Math.round(row.impressions / 6); return { ...row, clicks: Math.round(row.clicks / 6), impressions, rankedImpressions: dimension === 'date' ? 0 : impressions }; })); }
  seoOpportunities(id: string, period: Period = 28) { return this.request<SeoOpportunitiesReport>(`/sites/${id}/reports/seo-opportunities?${dateQuery(period, this.zone(id))}`); }
  seoTasks(id: string) { return this.request<SeoTaskList>(`/sites/${id}/seo-tasks`); }
  refreshSeoTasks(id: string, period: Period = 28) { return this.request<SeoTaskList>(`/sites/${id}/seo-tasks/refresh?${dateQuery(period, this.zone(id))}`, { method: 'POST' }); }
  seoTask(id: string, taskId: string) { return this.request<SeoTaskDetail>(`/sites/${id}/seo-tasks/${taskId}`); }
  updateSeoTask(id: string, taskId: string, update: { action: SeoTaskAction; days?: number; note?: string }) { return this.request<SeoTask>(`/sites/${id}/seo-tasks/${taskId}`, { method: 'PATCH', body: JSON.stringify(update) }); }
  revenueAttribution(id: string, period: Period = 28) { return this.request<RevenueAttributionReport>(`/sites/${id}/revenue-attribution?${dateQuery(period, this.zone(id))}`); }
  webVitals(id: string, period: Period = 28, filter: WebVitalsFilter = {}) {
    const device = filter.device ? `&device=${encodeURIComponent(filter.device)}` : '';
    const path = filter.path ? `&path=${encodeURIComponent(filter.path)}` : '';
    return this.request<WebVitalsReport>(`/sites/${id}/web-vitals?${dateQuery(period, this.zone(id))}${device}${path}`);
  }
  heatmap(id: string, period: Period = 28, filter: HeatmapFilter = {}) {
    const path = filter.path ? `&path=${encodeURIComponent(filter.path)}` : '';
    const viewport = filter.viewport ? `&viewport=${filter.viewport}` : '';
    return this.request<HeatmapReport>(`/sites/${id}/heatmaps?${dateQuery(period, this.zone(id))}${path}${viewport}`);
  }
  retentionCohorts(id: string, period: Period = 28) { return this.request<RetentionCohortsReport>(`/sites/${id}/retention-cohorts?${dateQuery(period, this.zone(id))}`); }
  stripeRevenue(id: string) { return this.request<StripeRevenueStatus>(`/sites/${id}/integrations/stripe`); }
  connectStripeRevenue(id: string, signingSecret: string | null, liveMode: boolean) { return this.request<StripeRevenueStatus>(`/sites/${id}/integrations/stripe`, { method: 'PUT', body: JSON.stringify({ signingSecret, liveMode }) }); }
  disconnectStripeRevenue(id: string) { return this.request<StripeRevenueStatus>(`/sites/${id}/integrations/stripe`, { method: 'DELETE' }); }
  providerRevenue(provider: RevenueProvider, id: string) { return this.request<ProviderRevenueStatus>(`/sites/${id}/integrations/${provider}`); }
  /** `secret` is the Stripe or Lemon Squeezy signing secret, Paddle's notification secret key or RevenueCat's authorization header value; `null` only issues the URL. */
  connectProviderRevenue(provider: RevenueProvider, id: string, secret: string | null, liveMode: boolean) {
    const field = provider === 'paddle' ? 'secretKey' : provider === 'revenuecat' ? 'authorizationHeader' : 'signingSecret';
    return this.request<ProviderRevenueStatus>(`/sites/${id}/integrations/${provider}`, { method: 'PUT', body: JSON.stringify({ [field]: secret, liveMode }) });
  }
  disconnectProviderRevenue(provider: RevenueProvider, id: string) { return this.request<ProviderRevenueStatus>(`/sites/${id}/integrations/${provider}`, { method: 'DELETE' }); }
  setRevenueAttribution(id: string, enabled: boolean) { return this.request<{ enabled: boolean }>(`/sites/${id}/revenue-attribution`, { method: 'PUT', body: JSON.stringify({ enabled }) }); }
  aiVisibility(id: string, period: Period = 28) { return this.request<AiVisibilityReport>(`/sites/${id}/ai-visibility?${dateQuery(period, this.zone(id))}`); }
  searchLandings(id: string, period: Period = 28) { return this.request<SearchLandingsReport>(`/sites/${id}/reports/search-landings?${dateQuery(period, this.zone(id))}`); }
  searchConsoleReport(id: string, dimension: SearchConsoleDimension = 'query', period: Period = 28) { return this.request<SearchConsoleRow[]>(`/sites/${id}/reports/search-console?${dateQuery(period, this.zone(id))}&dimension=${dimension}`, {}, () => demoSearchConsole(dimension, periodDays(period))); }
  reportSubscriptions(id: string) { return this.request<ReportSubscription[]>(`/sites/${id}/report-subscriptions`, {}, () => []); }
  createReportSubscription(id: string, subscription: Omit<ReportSubscription, 'id' | 'siteId' | 'nextRunAt' | 'createdAt' | 'lastSentAt' | 'lastStatus' | 'lastError' | 'signingSecret'>) { return this.request<ReportSubscription>(`/sites/${id}/report-subscriptions`, { method: 'POST', body: JSON.stringify(subscription) }); }
  updateReportSubscription(id: string, subscription: ReportSubscription) { return this.request<ReportSubscription>(`/sites/${id}/report-subscriptions/${subscription.id}`, { method: 'PUT', body: JSON.stringify(subscription) }); }
  deleteReportSubscription(id: string, subscriptionId: string) { return this.request<void>(`/sites/${id}/report-subscriptions/${subscriptionId}`, { method: 'DELETE' }); }
  deliverReportSubscription(id: string, subscriptionId: string) { return this.request<{ status: string }>(`/sites/${id}/report-subscriptions/${subscriptionId}/deliver`, { method: 'POST' }); }
  visitors(id: string, period: Period = 28) { return this.request<Visitor[]>(`/sites/${id}/visitors?${dateQuery(period, this.zone(id))}`, {}, () => [{ id: 'v1', country: 'United States', city: 'Portland', device: 'Desktop', browser: 'Firefox', page: '/docs', sessions: 4, lastSeen: new Date().toISOString() }]); }
  events(id: string, period: Period = 28) { return this.request<LiveEvent[]>(`/sites/${id}/events?${dateQuery(period, this.zone(id))}`, {}, () => [{ id: 'e1', type: 'pageview', page: '/docs/getting-started', visitorId: 'v1', country: 'US', city: 'Portland', timestamp: new Date().toISOString(), referrer: 'Google' }]); }
  async goals(id: string, period: Period = 28) { const rows = await this.request<WireGoal[]>(`/sites/${id}/goals?${dateQuery(period, this.zone(id))}`, {}, () => []); return rows.map((goal) => ({ id: goal.id, name: goal.name, type: 'event', target: goal.eventName ?? goal.event_name ?? '', conversions: goal.conversions ?? 0, conversionRate: goal.conversionRate ?? goal.conversion_rate ?? 0 })); }
  async createGoal(id: string, goal: Omit<Goal, 'id'>) { const row = await this.request<WireGoal>(`/sites/${id}/goals`, { method: 'POST', body: JSON.stringify({ name: goal.name, eventName: goal.target }) }, () => ({ ...goal, id: crypto.randomUUID(), eventName: goal.target })); return { id: row.id, name: row.name, type: 'event', target: row.eventName ?? row.event_name ?? goal.target, conversions: 0, conversionRate: 0 }; }
  exportUrl(id: string, period: Period) { return `${this.base}/sites/${id}/export.csv?${dateQuery(period, this.zone(id))}`; }
  streamUrl(id: string, token?: string) { const query = token ? `?token=${encodeURIComponent(token)}` : ''; return `${this.base}/sites/${id}/stream${query}`; }
  async downloadExport(id: string, period: Period, attempts = 0): Promise<Blob> {
    const sent = this.token;
    const response = await this.fetcher(`${this.base}/sites/${id}/export.csv?${dateQuery(period, this.zone(id))}`, { headers: sent ? { authorization: `Bearer ${sent}` } : {} });
    if (response.status === 401 && sent && !this.demo) {
      if (attempts < 2 && await this.refreshSession(sent)) return this.downloadExport(id, period, attempts + 1);
      this.onUnauthorized?.();
    }
    if (!response.ok) throw new ApiError(response.status, `Export failed (${response.status})`);
    return response.blob();
  }
}
