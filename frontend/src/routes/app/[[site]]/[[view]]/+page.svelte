<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import { goto, replaceState } from '$app/navigation';
  import { page } from '$app/state';
  import { PUBLIC_API_BASE_URL, PUBLIC_DEMO_MODE } from '$app/env/public';
  import {
    Activity,
    ArrowRight,
    BarChart3,
    Bell,
    ChevronDown,
    CircleDot,
    Compass,
    Download,
    Eye,
    FileText,
    Gauge,
    Goal as GoalIcon,
    Globe2,
    LayoutDashboard,
    LogOut,
    KeyRound,
    Menu,
    Monitor,
    Moon,
    Pause,
    Play,
    Layers,
    Plus,
    Radio,
    Search,
    Send,
    Settings,
    ShieldCheck,
    Timer,
    Smartphone,
    MapPin,
    Sun,
    Trash2,
    Users,
    X,
    Zap
  } from '@lucide/svelte';
  import {
    ApiClient,
    browserSession,
    dates,
    localDate,
    demoReport,
    type AntiAdblockSettings,
    type SiteIconSettings,
    type Anomaly,
    type Attribution,
    type CollectionHealth,
    type Funnel,
    type FunnelReport,
    type Goal,
    type Journey,
    type LiveEvent,
    type ExcludedTraffic,
    type Overview,
    type SiteOverview,
    type ReportRow,
    type AiVisibilityReport,
    type RevenueAttributionReport,
    type WebVitalsFilter,
    type WebVitalsReport,
    type RetentionCohortsReport,
    type HeatmapFilter,
    type HeatmapReport,
    type ReportSubscription,
    type BingDimension,
    type BingRow,
    type BingStatus,
    type BingSiteSetup,
    type SearchConsoleDimension,
    type SearchConsoleProperty,
    type SearchConsoleRow,
    type SearchConsoleStatus,
    type SeoOpportunitiesReport,
    type SearchLandingsReport,
    type SeoTask,
    type SeoTaskAction,
    type BillingStatus,
    type Site,
    type Visitor
  } from '#lib/api.ts';
  import { ApiError, tokenSubject } from '#lib/api.ts';
  import {
    WorkspaceSnapshots,
    isSessionExpired,
    needsTrackingWarning,
    workspaceStatus
  } from '#lib/workspace-state.ts';
  import WorkspaceState from '#lib/components/WorkspaceState.svelte';
  import ComparisonTable from '#lib/components/rollup/ComparisonTable.svelte';
  import OverlayChart from '#lib/components/rollup/OverlayChart.svelte';
  import ViewToggle from '#lib/components/rollup/ViewToggle.svelte';
  import { comparisonRows, opportunityAvailable, sortRows, type PortfolioLayout } from '#lib/comparison.ts';
  import { applyTheme, compactNumber, duration, flagEmoji, formatRate, ignoreVisitsLinks, portfolioTotals, sparklinePoints, type Theme } from '#lib/ui.ts';
  import {
    DEFAULT_RANGE,
    appHref,
    customPeriod,
    compareOptions,
    compareText,
    isSingleDay,
    parseRange,
    parseView,
    periodText,
    rangeKey,
    type DateRange,
    type SiteView
  } from '#lib/app-routes.ts';
  import ChangeBadge from '#lib/components/rollup/ChangeBadge.svelte';
  import SiteCard from '#lib/components/rollup/SiteCard.svelte';
  import PinToggle from '#lib/components/rollup/PinToggle.svelte';
  import PortfolioControls from '#lib/components/rollup/PortfolioControls.svelte';
  import PortfolioBranding from '#lib/components/rollup/PortfolioBranding.svelte';
  import { brandsForSite } from '#lib/branding.ts';
  import AttentionPanel from '#lib/components/rollup/AttentionPanel.svelte';
  import { parseFocus } from '#lib/attention.ts';
  import {
    EMPTY_PORTFOLIO,
    PortfolioRequests,
    filterPortfolio,
    pinFirst,
    resolvePortfolioFilter,
    type Portfolio,
    type PortfolioFilter
  } from '#lib/portfolio.ts';
  import { planAlert } from '#lib/billing.ts';
  import AntiAdblockSettingsPanel from '#lib/components/AntiAdblockSettings.svelte';
  import TrackingHealthCard from '#lib/components/TrackingHealthCard.svelte';
  import ReportTable from '#lib/components/ReportTable.svelte';
  import TrafficChart from '#lib/components/TrafficChart.svelte';
  import DateRangePicker from '#lib/components/DateRangePicker.svelte';
  import TrafficViewSwitch from '#lib/components/TrafficViewSwitch.svelte';
  import {
    BOT_REASON_LABELS,
    TRAFFIC_VIEW_NOTICE,
    loadTrafficView,
    saveTrafficView,
    type TrafficView
  } from '#lib/traffic-view.ts';
  import InsightsView from '#lib/components/insights/InsightsView.svelte';
  import AiVisibility from '#lib/components/insights/AiVisibility.svelte';
  import { RevenueSettings } from '#lib/revenue-settings.ts';
  import RevenueAttribution from '#lib/components/insights/RevenueAttribution.svelte';
  import StripeRevenue from '#lib/components/insights/StripeRevenue.svelte';
  import WebVitals from '#lib/components/insights/WebVitals.svelte';
  import RetentionCohorts from '#lib/components/insights/RetentionCohorts.svelte';
  import Heatmap from '#lib/components/insights/Heatmap.svelte';
  import SearchConsoleView from '#lib/components/SearchConsoleView.svelte';
  import BingWebmasterView from '#lib/components/BingWebmasterView.svelte';
  import SeoOpportunities from '#lib/components/SeoOpportunities.svelte';
  import SearchLandings from '#lib/components/SearchLandings.svelte';
  import SeoTasks from '#lib/components/SeoTasks.svelte';
  import { SeoTaskLoadGenerations } from '#lib/seo-task-loads.ts';
  import type { IconDimension } from '#lib/components/DimensionIcon.svelte';
  import SiteIcon from '#lib/components/SiteIcon.svelte';
  import SiteIconSettingsCard from '#lib/components/SiteIconSettings.svelte';
  import InternalDomainsSettingsCard from '#lib/components/InternalDomainsSettings.svelte';
  import ExcludedPathsSettingsCard from '#lib/components/ExcludedPathsSettings.svelte';
  import HeatmapSettingsCard from '#lib/components/HeatmapSettings.svelte';
  import ShareLinksSettingsCard from '#lib/components/ShareLinksSettings.svelte';
  import { trackActivation } from '#lib/activation.ts';
  import MilestoneReport from '#lib/components/MilestoneReport.svelte';
  import SpyView, { type StreamState } from '#lib/components/spy/SpyView.svelte';
  import VisitorDrawer from '#lib/components/spy/VisitorDrawer.svelte';

  type View = 'rollup' | SiteView;
  const demo = PUBLIC_DEMO_MODE === 'true';
  const apiBase = PUBLIC_API_BASE_URL || '/api';
  const api = new ApiClient(apiBase, fetch, demo);
  // An expired or revoked session must clear the stored token, or /login would bounce straight back here.
  api.onUnauthorized = () => {
    // Never fall back to onboarding or another account's cached sites while signing in again.
    sessionExpired = true;
    sitesRequest++;
    sites = [];
    site = null;
    snapshots.clear();
    api.forgetSession();
    source?.close();
    void goto('/login');
  };
  const nav: Array<{ id: SiteView; label: string; icon: typeof Activity }> = [
    { id: 'overview', label: 'Overview', icon: Gauge },
    { id: 'insights', label: 'Insights', icon: BarChart3 },
    { id: 'spy', label: 'Spy', icon: Eye },
    { id: 'pages', label: 'Pages', icon: FileText },
    { id: 'referrers', label: 'Referrers', icon: Activity },
    { id: 'countries', label: 'Countries', icon: Globe2 },
    { id: 'regions', label: 'Regions', icon: MapPin },
    { id: 'cities', label: 'Cities', icon: MapPin },
    { id: 'devices', label: 'Devices', icon: Monitor },
    { id: 'browsers', label: 'Browsers', icon: Compass },
    { id: 'operating-systems', label: 'Operating systems', icon: Smartphone },
    { id: 'campaigns', label: 'Campaigns', icon: Zap },
    { id: 'search', label: 'Search Console', icon: Search },
    { id: 'bing', label: 'Bing Webmaster', icon: Search },
    { id: 'visitors', label: 'Visitors', icon: Users },
    { id: 'goals', label: 'Goals', icon: GoalIcon },
    { id: 'settings', label: 'Settings', icon: Settings }
  ];
  let ready = $state(false);
  // Routing waits for the first site list so /app/{siteId} can resolve to a loaded site.
  let sitesLoaded = $state(false);
  let sites = $state<Site[]>([]);
  let site = $state<Site | null>(null);
  let view = $state<View>('rollup');
  let range = $state<DateRange>(DEFAULT_RANGE);
  let loading = $state(false);
  let error = $state('');
  // The All sites page distinguishes loading, failure, expiry, and a genuinely empty workspace.
  let sessionExpired = $state(false);
  // When the sites on screen after a failed load were fetched (same account and query only).
  let staleAt = $state<Date | null>(null);
  // The last site-list load failed; a later successful background refresh clears its error.
  let sitesFailed = $state(false);
  const snapshots = new WorkspaceSnapshots();
  const currentAccount = () => (demo ? 'demo' : tokenSubject(api.accessToken));
  const workspace = $derived(
    workspaceStatus({
      loading,
      loaded: sitesLoaded,
      // Other notices (an unknown site link, a failed export) don't make the site list a failure.
      error: sitesFailed ? error || 'Could not load sites.' : '',
      sites,
      expired: sessionExpired
    })
  );
  let menuOpen = $state(false);
  let overview = $state<Overview | null>(null);
  let reportWindow = $state<{ id: string; range: string; from: string; to: string; traffic: TrafficView }>();
  let report = $state<ReportRow[]>([]);
  let topPages = $state<ReportRow[]>([]);
  let topReferrers = $state<ReportRow[]>([]);
  let visitors = $state<Visitor[]>([]);
  let events = $state<LiveEvent[]>([]);
  // Spy totals need every event in the last 30 minutes; `events` is a capped display feed.
  let liveWindow = $state<LiveEvent[]>([]);
  const LIVE_WINDOW_MS = 30 * 60000;
  function addToWindow(items: LiveEvent[]) {
    const since = Date.now() - LIVE_WINDOW_MS;
    const byId = new Map(liveWindow.map((item) => [item.id, item]));
    for (const item of items) byId.set(item.id, item);
    liveWindow = [...byId.values()].filter((item) => new Date(item.timestamp).getTime() >= since);
  }
  let goals = $state<Goal[]>([]);
  let journeys = $state<Journey[]>([]);
  let attribution = $state<Attribution[]>([]);
  let anomalies = $state<Anomaly[]>([]);
  let funnels = $state<Funnel[]>([]);
  let funnelReports = $state<FunnelReport[]>([]);
  type InsightSection = 'attribution' | 'journeys' | 'anomalies' | 'funnels' | 'reports';
  let insightFailures = $state(new Set<InsightSection>());
  let landingPages = $state<ReportRow[]>([]);
  let exitPages = $state<ReportRow[]>([]);
  let sources = $state<ReportRow[]>([]);
  let content = $state<ReportRow[]>([]);
  let aiReferrers = $state<ReportRow[]>([]);
  let aiCrawlers = $state<ReportRow[]>([]);
  let aiVisibility = $state<AiVisibilityReport | null>(null);
  let aiVisibilityFailed = $state(false);
  const revenueSettings = new RevenueSettings();
  let revenueAttribution = $state<RevenueAttributionReport | null>(null);
  let revenueFailed = $state(false);
  let revenueWindow = $state(0);
  let retention = $state<RetentionCohortsReport | null>(null);
  let retentionFailed = $state(false);
  let webVitals = $state<WebVitalsReport | null>(null);
  let webVitalsFailed = $state(false);
  /** Device/page filter for the Web Vitals panel, kept per site while browsing. */
  let webVitalsFilter = $state<{ site: string; device: string | null; path: string | null } | null>(null);
  let webVitalsRequest = 0;
  const vitalsFilterFor = (id: string): WebVitalsFilter =>
    webVitalsFilter?.site === id ? { device: webVitalsFilter.device, path: webVitalsFilter.path } : {};
  async function filterWebVitals(filter: Required<WebVitalsFilter>) {
    if (!site) return;
    const id = site.id;
    webVitalsFilter = { site: id, device: filter.device, path: filter.path };
    const span = dates(range.period, site.timezone);
    const request = ++webVitalsRequest;
    try {
      const next = await api.webVitals(id, customPeriod(span.from, span.to), vitalsFilterFor(id));
      if (request !== webVitalsRequest || site?.id !== id) return;
      webVitals = next;
      webVitalsFailed = false;
    } catch {
      if (request === webVitalsRequest && site?.id === id) webVitalsFailed = true;
    }
  }
  let heatmap = $state<HeatmapReport | null>(null);
  let heatmapFailed = $state(false);
  /** Page and screen width of the heatmap panel, kept per site while browsing. */
  let heatmapFilter: { site: string; value: HeatmapFilter } | null = null;
  let heatmapRequest = 0;
  const heatmapFilterFor = (id: string): HeatmapFilter => (heatmapFilter?.site === id ? heatmapFilter.value : {});
  async function filterHeatmap(value: HeatmapFilter) {
    if (!site) return;
    const id = site.id;
    heatmapFilter = { site: id, value };
    const span = dates(range.period, site.timezone);
    const request = ++heatmapRequest;
    try {
      const next = await api.heatmap(id, customPeriod(span.from, span.to), value);
      if (request !== heatmapRequest || site?.id !== id) return;
      heatmap = next;
      heatmapFailed = false;
    } catch {
      if (request === heatmapRequest && site?.id === id) heatmapFailed = true;
    }
  }
  let collectionHealth = $state<CollectionHealth | null>(null);
  // Refresh only the counters, never the outbound installation probe or editable settings.
  $effect(() => {
    const id = site?.id;
    if (!id || view !== 'settings' || demo) return;
    let active = true;
    let pending = false;
    const timer = window.setInterval(async () => {
      if (pending || document.hidden) return;
      pending = true;
      try {
        const latest = await api.collectionHealth(id);
        if (active) collectionHealth = latest;
      } catch { /* Keep the last successful reading until the next poll. */ }
      finally { pending = false; }
    }, 60_000);
    return () => { active = false; window.clearInterval(timer); };
  });
  // Status and reports are keyed by site (and range), so one site's data can never render
  // under another; the page only ever reads the selected site's entry.
  let searchConsoleBySite = $state<Record<string, SearchConsoleStatus>>({});
  const searchConsole = $derived(site ? (searchConsoleBySite[site.id] ?? null) : null);
  const setSearchConsole = (id: string, status: SearchConsoleStatus) =>
    (searchConsoleBySite = { ...searchConsoleBySite, [id]: status });
  const searchDimensions: SearchConsoleDimension[] = ['query', 'page', 'country', 'device', 'date'];
  const emptySearchReports = (): Record<SearchConsoleDimension, SearchConsoleRow[]> => ({
    query: [],
    page: [],
    country: [],
    device: [],
    date: []
  });
  let searchReportsByKey = $state<Record<string, Record<SearchConsoleDimension, SearchConsoleRow[]>>>({});
  const searchReports = $derived(
    (site && searchReportsByKey[`${site.id}:${range.period}`]) || emptySearchReports()
  );
  // The DNS record Google needs before a property Slimlytics added can be verified.
  let searchConsoleProperty = $state<SearchConsoleProperty | null>(null);
  let searchConsoleBusy = $state(false);
  let searchConsoleNotice = $state('');
  // The site the pending DNS record and notice belong to; switching sites clears them.
  let searchConsoleSetupSite: string | null = null;
  // Bumped by each search load, so a slower, older load never overwrites a newer one.
  let searchLoadGeneration = 0;
  // Bumped by each add, verify, or disconnect, so only the latest one applies its result.
  let searchConsoleOp = 0;
  // Bumped when an integration change starts and when it finishes; a load that overlapped one may
  // hold an older status, so it must not overwrite the status the change left behind.
  let searchConsoleChanges = 0;
  let bingBySite = $state<Record<string, BingStatus>>({});
  const bing = $derived(site ? (bingBySite[site.id] ?? null) : null);
  const setBing = (id: string, status: BingStatus) => (bingBySite = { ...bingBySite, [id]: status });
  const bingDimensions: BingDimension[] = ['query', 'page', 'date'];
  const emptyBingReports = (): Record<BingDimension, BingRow[]> => ({ query: [], page: [], date: [] });
  let bingReportsByKey = $state<Record<string, Record<BingDimension, BingRow[]>>>({});
  let seoResult = $state<{ key: string; report: SeoOpportunitiesReport | null }>();
  const seoKey = $derived(JSON.stringify([site?.id, range.period, view]));
  const seoReport = $derived(seoResult?.key === seoKey ? seoResult.report : undefined);
  async function loadSeo(id: string, period: typeof range.period, valid: () => boolean) {
    if (!valid()) return;
    const key = seoKey;
    seoResult = undefined;
    landingsResult = undefined;
    const landings = view === 'search' ? api.searchLandings(id, period).catch(() => null) : Promise.resolve(null);
    void loadSeoTasks(id);
    const report = await api.seoOpportunities(id, period).catch(() => null);
    if (valid() && key === seoKey) seoResult = { key, report };
    const landingReport = await landings;
    if (valid() && key === seoKey) landingsResult = { key, report: landingReport };
  }
  // Persisted SEO tasks per site (both engines); null when they could not be loaded.
  let seoTasksBySite = $state<Record<string, SeoTask[] | null>>({});
  let seoEditable = $state<Record<string, boolean>>({});
  // A background SEO load can overlap an explicit refresh or task action. Per-site generations
  // ensure only the newest request may replace the list that controls just changed.
  const seoTaskLoads = new SeoTaskLoadGenerations();
  async function loadSeoTasks(id: string, generation = seoTaskLoads.begin(id)) {
    const list = await api.seoTasks(id).catch(() => null);
    if (!seoTaskLoads.isCurrent(id, generation)) return;
    seoEditable = { ...seoEditable, [id]: list?.canEdit === true };
    seoTasksBySite = { ...seoTasksBySite, [id]: list?.tasks ?? null };
  }
  async function refreshSeoTasks(id: string) {
    const generation = await seoTaskLoads.mutate(id, () => api.refreshSeoTasks(id, range.period));
    await loadSeoTasks(id, generation);
  }
  async function updateSeoTask(id: string, task: SeoTask, update: { action: SeoTaskAction; days?: number; note?: string }) {
    const generation = await seoTaskLoads.mutate(id, () => api.updateSeoTask(id, task.id, update));
    await loadSeoTasks(id, generation);
  }
  let landingsResult = $state<{ key: string; report: SearchLandingsReport | null }>();
  const landingsReport = $derived(landingsResult?.key === seoKey ? landingsResult.report : undefined);
  const bingReports = $derived((site && bingReportsByKey[`${site.id}:${range.period}`]) || emptyBingReports());
  let bingApiKey = $state('');
  // Sites with a connect or disconnect in flight; their controls stay disabled until it ends, even
  // across navigation, so a second change can never race the first on the server.
  let bingPending = $state<Record<string, boolean>>({});
  const bingBusy = $derived(Boolean(site && bingPending[site.id]));
  const setBingPending = (id: string, pending: boolean) => (bingPending = { ...bingPending, [id]: pending });
  let bingNotice = $state('');
  // The verification records for a site just added to Bing; cleared when the site changes.
  let bingSiteSetup = $state<Extract<BingSiteSetup, { verified: false }> | null>(null);
  // Shown only while it still matches the site's domain: records for an old domain can't verify the new one.
  const bingSetup = $derived(
    bingSiteSetup && site &&
      bingSiteSetup.siteUrl.replace(/\/+$/, '').toLowerCase() === `https://${site.domain.toLowerCase()}`
      ? bingSiteSetup
      : null
  );
  /** Where a Bing sign-in keeps its state across the redirect (Bing may not return it). */
  const bingOAuthKey = 'slimlytics:bing-oauth';
  // Bumped by each Bing load and change, so an older load never overwrites a newer result.
  const bingGenerations: Record<string, number> = {};
  const bumpBing = (id: string) => (bingGenerations[id] = (bingGenerations[id] ?? 0) + 1);
  /** Ends a connect or disconnect: loads of that site that overlapped it are discarded, so reload. */
  function finishBingChange(id: string) {
    bumpBing(id);
    // Verification records belong to the connection that added the site.
    if (site?.id === id) bingSiteSetup = null;
    // The server drops a site's metrics on connect and disconnect, so its cached reports are stale.
    bingReportsByKey = Object.fromEntries(
      Object.entries(bingReportsByKey).filter(([key]) => !key.startsWith(`${id}:`))
    );
    if (site?.id === id && (view === 'bing' || view === 'settings')) void refreshViewQuietly().catch(() => {});
  }
  // Bumped by each connect and disconnect; only the latest, on the still-selected site, may touch
  // the shared key field, notice, and busy state.
  let bingOp = 0;
  // Per-site version of connect and disconnect, so a slow response never overwrites the status a
  // later change on that site left behind, even across navigation.
  const bingVersions: Record<string, number> = {};
  let reportSubscriptions = $state<ReportSubscription[]>([]);
  let briefName = $state('Weekly marketing brief');
  let briefWebhook = $state('');
  let briefFrequency = $state<'daily' | 'weekly'>('weekly');
  let briefAnomaliesOnly = $state(false);
  let newSigningSecret = $state('');
  let paused = $state(false);
  let streamState = $state<StreamState>('connecting');
  let spyFilter = $state('');
  let selectedVisitor = $state<Visitor | null>(null);
  let source: EventSource | null = null;
  let theme = $state<Theme>('system');
  // Which traffic the overview, all-sites cards, and dimension reports count, for every site.
  let preferredTraffic = $state<TrafficView>('human');
  let traffic = $derived(page.url.searchParams.get('traffic') === 'human' ? 'human' : preferredTraffic);
  // Events bot detection left out of the open site's range, by reason.
  let excluded = $state<ExcludedTraffic | null>(null);
  let newGoal = $state(false);
  let goalName = $state('');
  let goalTarget = $state('');
  let newSite = $state(false);
  let siteName = $state('');
  let siteDomain = $state('');
  let siteError = $state('');
  let isAdmin = $state(false);
  let initials = $state('');
  // Ticks with the refresh below, so the picker's "today" moves on at midnight.
  let clock = $state(new Date());
  const today = $derived(localDate(clock, site?.timezone));

  onMount(() => {
    theme = (localStorage.getItem('slimlytics_theme') ?? 'system') as Theme;
    preferredTraffic = loadTrafficView();
    api.useSession(browserSession);
    if (!api.accessToken && !demo) {
      void goto('/login');
      return;
    }
    if (demo) api.setToken('demo');
    range = rangeParam;
    ready = true;
    void loadSites();
    if (!demo)
      void api
        .me()
        .then((account) => {
          isAdmin = account.isAdmin ?? false;
          initials = account.email.slice(0, 2).toUpperCase();
        })
        .catch(() => {});
    // Keep stats fresh while the dashboard stays open (e.g. phone browsing + desktop dashboard).
    // Analytical/historical views and billing refresh on a slower cadence; live Spy skips polling
    // while its EventSource is connected, and focus+visibilitychange bursts are coalesced.
    const refresh = (fromVisibility = false) => {
      clock = new Date();
      if (!ready || sessionExpired || document.visibilityState !== 'visible' || loading || summariesPending) return;
      const nowMs = Date.now();
      if (fromVisibility && nowMs - lastRefreshAt < 4_000) return;
      if (!site) {
        if (!quietRefreshing) {
          lastRefreshAt = nowMs;
          quietRefreshing = true;
          void (sitesFailed ? loadSites() : refreshSitesQuietly())
            .catch(() => {})
            .finally(() => (quietRefreshing = false));
        }
        if (nowMs - lastBillingRefreshAt >= 300_000) {
          lastBillingRefreshAt = nowMs;
          void refreshBillingQuietly();
        }
        return;
      }
      if (view === 'settings' || view === 'search' || view === 'bing') return;
      if (view === 'spy' && streamState === 'live') {
        // Live SSE keeps events fresh; only refresh the visitor country summary every 60s.
        if (!fromVisibility && nowMs - lastRefreshAt < 60_000) return;
        if (quietViewRefreshing) return;
        const activeSiteId = site.id;
        lastRefreshAt = nowMs;
        quietViewRefreshing = true;
        void api
          .visitors(activeSiteId)
          .then((rows) => {
            if (site?.id === activeSiteId && view === 'spy') visitors = rows;
          })
          .catch(() => {})
          .finally(() => (quietViewRefreshing = false));
        return;
      }
      const slowView = view !== 'overview' && view !== 'spy';
      if (!fromVisibility && slowView && nowMs - lastRefreshAt < 60_000) return;
      if (quietViewRefreshing) return;
      lastRefreshAt = nowMs;
      quietViewRefreshing = true;
      void refreshViewQuietly()
        .catch(() => {})
        .finally(() => (quietViewRefreshing = false));
    };
    const interval = window.setInterval(() => refresh(false), 15_000);
    const onFocus = () => refresh(true);
    const onStorage = () => {
      if (demo || !ready || sessionExpired) return;
      const stored = browserSession.load().token;
      if (stored !== api.accessToken && (!currentAccount() || tokenSubject(stored) !== currentAccount()))
        api.onUnauthorized?.();
    };
    window.addEventListener('storage', onStorage);
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onFocus);
    return () => {
      closeSpyStream();
      window.clearInterval(interval);
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('storage', onStorage);
      document.removeEventListener('visibilitychange', onFocus);
    };
  });

  // The URL is the source of truth for the site, panel, and date range.
  // A message that must survive the redirect it triggers (e.g. an unknown site ID).
  let routeNotice = '';
  const siteParam = $derived(page.params.site);
  const viewParam = $derived(page.params.view);
  const rangeParam = $derived(parseRange(page.url.searchParams));
  const attentionFocus = $derived(parseFocus(page.url.searchParams));
  $effect(() => {
    const route = { siteId: siteParam, segment: viewParam, nextRange: rangeParam };
    if (!sitesLoaded) return;
    untrack(() => void applyRoute(route));
  });

  async function applyRoute({
    siteId,
    segment,
    nextRange
  }: {
    siteId: string | undefined;
    segment: string | undefined;
    nextRange: DateRange;
  }) {
    range = nextRange;
    menuOpen = false;
    // Keep a site-list failure visible; it is cleared only by a successful load.
    error = sitesFailed ? error : routeNotice;
    routeNotice = '';
    if (!siteId && (page.url.searchParams.has('code') || page.url.searchParams.has('error'))) {
      if (await finishBingOAuth()) return;
    }
    if (!siteId) {
      // Search Console's OAuth callback returns to /app?site={id}; send it to that site's settings.
      const returning = page.url.searchParams.get('site');
      if (returning) return void goto(appHref(returning, 'settings', range), { replaceState: true });
      source?.close();
      site = null;
      view = 'rollup';
      // A site load still in flight no longer owns the spinner or the error banner.
      viewLoads++;
      latestViewWindow = '';
      const rolledOver = sites.some((item) => {
        const cached = item.overview?.summaryDates;
        if (!cached) return false;
        const span = dates(range.period, item.timezone);
        return cached.from !== span.from || cached.to !== span.to;
      });
      if ((sitesRange !== dataKey(range) || rolledOver) && !sessionExpired) await loadSites();
      else loading = false;
      return;
    }
    const next = sites.find((item) => item.id === siteId);
    const nextView = parseView(segment);
    if (!next && sitesFailed) {
      // The list didn't load, so the site may well exist: show the failure and retry, not "not found".
      site = null;
      view = 'rollup';
      error = error || 'Could not load sites.';
      return;
    }
    if (!next) {
      routeNotice = 'That site was not found in your workspace.';
      return void goto(appHref(null, null, range), { replaceState: true });
    }
    if (!nextView) return void goto(appHref(siteId, 'overview', range), { replaceState: true });
    site = next;
    view = nextView;
    await loadView();
  }
  /** Data loaded for a range is only reusable under the same traffic view. */
  function dataKey(value: DateRange) {
    return `${rangeKey(value)}|${traffic}`;
  }
  const DIMENSION_VIEWS = ['pages', 'referrers', 'countries', 'regions', 'cities', 'devices', 'browsers', 'operating-systems', 'campaigns'];
  /** Views whose numbers follow the traffic switch; goals, insights, visitors and the rest count people only. */
  const followsTraffic = $derived(!site || view === 'overview' || DIMENSION_VIEWS.includes(view));
  function changeTraffic(next: TrafficView) {
    preferredTraffic = next;
    saveTrafficView(next);
    // Every site's cards and the open view were counted under the old view.
    sitesRange = null;
    if (page.url.searchParams.get('traffic') === 'human') {
      const url = new URL(page.url.href);
      url.searchParams.delete('traffic');
      void goto(url, { replaceState: true });
      return;
    }
    if (site) void loadView();
    else void loadSites();
  }

  function changeRange(next: DateRange) {
    // A comparison the new period does not offer falls back to the previous period.
    const compare = compareOptions(next.period).some((option) => option.value === next.compare) ? next.compare : 'previous';
    void goto(appHref(site?.id, site ? (view as SiteView) : null, { ...next, compare }), { reset: false });
  }

  async function logout() {
    sitesRequest++;
    snapshots.clear();
    ready = false;
    source?.close();
    await api.logout();
    void goto('/');
  }
  // Hosted-plan billing; stays { enabled: false } on self-hosted installs.
  let billingStatus = $state<BillingStatus>({ enabled: false });
  // True once the server has answered; until then a failed load is retried on refresh.
  let billingKnown = false;
  let billingNotice = $state('');
  async function loadBilling() {
    try {
      billingStatus = await api.billing();
      billingKnown = true;
    } catch {
      // Keep the last good status on a transient failure; only an unknown state hides billing.
      if (!billingKnown) billingStatus = { enabled: false };
    }
  }
  // Keeps usage meters and limit warnings current (and rolls over at UTC midnight) without
  // hiding the card on a transient error.
  async function refreshBillingQuietly() {
    if (billingKnown && !billingStatus.enabled) return;
    try {
      billingStatus = await api.billing();
      billingKnown = true;
    } catch {
      /* keep the last known status */
    }
  }
  // The plan and its upgrades live on the account page; the dashboard only flags what needs doing.
  const planNotice = $derived(planAlert(billingStatus));
  // Returning from Stripe Checkout: the webhook updates the plan asynchronously, so re-check
  // briefly until it lands.
  async function confirmCheckout() {
    billingNotice = 'Thanks! Your subscription is being activated…';
    // Activated means a subscription in good standing, whether the webhook landed before the
    // page's first billing fetch or during the polling below.
    const isActive = () =>
      billingStatus.planSource === 'stripe' &&
      ['active', 'trialing'].includes(billingStatus.subscriptionStatus ?? '');
    let activated = isActive();
    for (let attempt = 0; attempt < 8 && !activated; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 1500));
      await loadBilling();
      activated = isActive();
    }
    if (!activated) {
      // Keep ?billing=success so a reload checks again; the regular refresh also picks it up.
      billingNotice = 'Payment received. Your plan is still activating — this can take a minute; refresh to check.';
      return;
    }
    billingNotice = `You’re on the ${billingStatus.plan?.name} plan.`;
    // Drop ?billing=success only if the user is still on the page they returned to.
    if (page.url.searchParams.get('billing') === 'success' && !site) {
      replaceState(appHref(null, null, range), page.state);
    }
  }

  function failSites(reason: unknown, key: string) {
    if (isSessionExpired(reason)) sessionExpired = true;
    if (sessionExpired || (reason instanceof ApiError && reason.status === 403)) snapshots.clear();
    sitesFailed = true;
    error = reason instanceof Error ? reason.message : 'Could not load sites.';
    summariesPending = false;
    const stale = snapshots.recall(currentAccount(), key);
    sites = stale?.sites ?? [];
    staleAt = stale?.at ?? null;
    sitesRange = key;
  }

  async function loadSites() {
    // Back navigation must supersede a pending load even when returning to the last completed range.
    sitesRange = null;
    loading = true;
    error = '';
    const recovering = sitesFailed;
    void loadPortfolio();
    void loadBilling().then(() => {
      if (page.url.searchParams.get('billing') === 'success') void confirmCheckout();
    });
    const requested = range;
    const requestedKey = dataKey(requested);
    const request = ++sitesRequest;
    const isDeepLink = Boolean(page.params.site);
    // Start multi-site summaries immediately only for the All-sites rollup; deep links to a
    // single site skip the heavy multi-site aggregation so the site's own view loads faster.
    const listed = api.sites();
    const summaries = isDeepLink ? null : api.siteSummaries(requested, listed, traffic);
    let listedAt: Date;
    summaries?.catch(() => {});
    try {
      const loaded = await listed;
      if (request !== sitesRequest) return;
      // Never restore sites missing from a newer, authoritative list.
      snapshots.clear();
      sites = loaded.map((item) => ({ ...item, overview: undefined }));
      listedAt = new Date();
      snapshots.remember(currentAccount(), requestedKey, sites, listedAt);
      staleAt = null;
      sitesFailed = false;
      if (summaries) {
        // The stats for this range are on their way; returning to All sites must not reload them.
        sitesRange = requestedKey;
        summariesPending = true;
      } else {
        sitesRange = null;
        summariesPending = false;
      }
    } catch (reason) {
      if (request === sitesRequest) failSites(reason, requestedKey);
      return;
    } finally {
      if (request === sitesRequest) {
        loading = false;
        sitesLoaded = true;
      }
    }
    // Retrying a deep link whose first list load failed: open the requested site now.
    if (recovering && page.params.site && !site)
      void applyRoute({ siteId: page.params.site, segment: page.params.view, nextRange: range });
    if (!summaries) return;
    try {
      const overviews = await summaries;
      if (request !== sitesRequest) return;
      // Apply to the current list: sites added or edited while the stats loaded must survive.
      sites = applySummaries(sites, overviews);
      snapshots.remember(currentAccount(), requestedKey, sites, listedAt);
    } catch {
      // Cards without an overview show as unavailable; the periodic refresh retries.
    } finally {
      if (request === sitesRequest) summariesPending = false;
    }
  }
  // Per-user pins and groups. Tagged with the account that loaded them so a sign-in switch
  // never shows another user's organization, even briefly.
  let portfolioState = $state<{ account: string | undefined; value: Portfolio }>({ account: undefined, value: EMPTY_PORTFOLIO });
  let portfolioError = $state('');
  const portfolioRequests = new PortfolioRequests();
  let portfolioChoice = $state<string>('all');
  const portfolio = $derived(portfolioState.account === currentAccount() ? portfolioState.value : EMPTY_PORTFOLIO);
  // A remembered or chosen group that was deleted (here or elsewhere) shows everything.
  const portfolioFilter = $derived(resolvePortfolioFilter(portfolioChoice, portfolio));
  const filterKey = () => `slimlytics_portfolio_filter:${currentAccount()}`;
  // White-label settings are open for this group (#161); they close if it is deleted or hidden.
  let brandingId = $state<string | null>(null);
  const brandingGroup = $derived(
    portfolioFilter === `group:${brandingId}` ? portfolio.groups.find((group) => group.id === brandingId) : undefined
  );
  let pendingPins = $state<string[]>([]);
  let portfolioReady = $state(false);
  async function loadPortfolio() {
    const current = portfolioRequests.read();
    if (!current) return;
    if (portfolioState.account !== currentAccount()) portfolioReady = false;
    const account = currentAccount();
    try {
      const value = await api.portfolio();
      if (!current() || currentAccount() !== account) return;
      portfolioState = { account, value };
      portfolioError = '';
      if (!portfolioReady) portfolioChoice = localStorage.getItem(filterKey()) ?? 'all';
      portfolioReady = true;
    } catch {
      if (!current() || currentAccount() !== account) return;
      if (portfolioReady) {
        portfolioError = 'Pins and groups couldn’t refresh; showing the last saved view.';
        return;
      }
      portfolioState = { account, value: EMPTY_PORTFOLIO };
      portfolioChoice = 'all';
      portfolioReady = false;
      portfolioError = 'Pins and groups couldn’t load; showing all sites.';
    }
  }
  function choosePortfolio(next: PortfolioFilter) {
    portfolioChoice = next;
    localStorage.setItem(filterKey(), next);
  }
  async function togglePin(siteId: string) {
    const account = currentAccount();
    const pinned = portfolio.favorites.includes(siteId);
    if (pendingPins.includes(siteId)) return;
    pendingPins = [...pendingPins, siteId];
    try {
      await portfolioRequests.write(() => api.setFavorite(siteId, !pinned));
      if (account !== currentAccount()) return;
      const favorites = portfolio.favorites.filter((id) => id !== siteId);
      if (!pinned) favorites.push(siteId);
      portfolioState = { account, value: { ...portfolio, favorites } };
    } catch (reason) {
      if (account === currentAccount()) error = reason instanceof Error ? reason.message : 'Could not update pinned sites.';
    } finally {
      pendingPins = pendingPins.filter((id) => id !== siteId);
    }
  }
  async function saveGroup(group: { id?: string; name: string; siteIds: string[] }) {
    const account = currentAccount();
    const saved = await portfolioRequests.write(() => group.id
      ? api.updatePortfolioGroup(group.id, { name: group.name, siteIds: group.siteIds })
      : api.createPortfolioGroup(group.name, group.siteIds));
    if (currentAccount() !== account) return saved;
    if (portfolioState.account === account) {
      const groups = [...portfolio.groups.filter((item) => item.id !== saved.id), saved].sort((a, b) =>
        a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })
      );
      portfolioState = { account, value: { ...portfolio, groups } };
    }
    choosePortfolio(`group:${saved.id}`);
    return saved;
  }
  async function deleteGroup(id: string) {
    const account = currentAccount();
    await portfolioRequests.write(() => api.deletePortfolioGroup(id));
    if (currentAccount() !== account) return;
    if (portfolioState.account === account)
      portfolioState = { account, value: { ...portfolio, groups: portfolio.groups.filter((group) => group.id !== id) } };
    choosePortfolio('all');
  }
  // The date range the workspace overviews were loaded with. A site view can change the
  // range, so returning to All sites must reload when it no longer matches.
  let sitesRange: string | null = null;
  // Bumped per site-list load so a slower, older response cannot overwrite a newer one.
  let sitesRequest = 0;
  // Counts local site edits so a background refresh fetched before one cannot undo it.
  let sitesEdits = 0;
  function invalidateSnapshot() {
    sitesEdits++;
    snapshots.clear();
  }
  // A background refresh is in flight; later ticks wait rather than superseding it forever.
  let quietRefreshing = false;
  let quietViewRefreshing = false;
  let lastRefreshAt = 0;
  let lastBillingRefreshAt = Date.now();
  let pendingStreamEvents: LiveEvent[] = [];
  let streamFlushTimer: number | undefined;
  function closeSpyStream() {
    source?.close();
    source = null;
    pendingStreamEvents = [];
    if (streamFlushTimer !== undefined) {
      window.clearTimeout(streamFlushTimer);
      streamFlushTimer = undefined;
    }
  }
  // The site list is showing but its stats are still loading.
  let summariesPending = $state(false);
  function applySummaries(loaded: Site[], overviews: Map<string, SiteOverview>): Site[] {
    return loaded.map((item) => ({ ...item, overview: overviews.get(item.id) ?? item.overview }));
  }
  async function refreshSitesQuietly() {
    void loadPortfolio();
    const requested = range;
    const requestedKey = dataKey(requested);
    const request = ++sitesRequest;
    const edits = sitesEdits;
    const listed = api.sites();
    const loaded = await listed.catch((reason) => {
      if (request === sitesRequest && edits === sitesEdits && !site) failSites(reason, requestedKey);
      return null;
    });
    if (!loaded || request !== sitesRequest || edits !== sitesEdits || site) return;
    // A successful list can revoke access even if the summary endpoint is down.
    const overviews = await api.siteSummaries(requested, loaded, traffic).catch(() => new Map<string, SiteOverview>());
    // A site added or edited meanwhile is newer than this snapshot; the next tick picks it up.
    if (request !== sitesRequest || edits !== sitesEdits || site) return;
    sites = applySummaries(loaded, overviews);
    sitesRange = requestedKey;
    snapshots.remember(currentAccount(), requestedKey, sites);
    // A background refresh that succeeds also recovers from an earlier failure.
    if (sitesFailed && !site) error = '';
    sitesFailed = false;
    staleAt = null;
  }
  let viewLoads = 0;
  async function loadView() {
    if (!site) return;
    // Only the newest load may end the spinner or report an error; an older one finishing
    // first would show the previous range's data or error under the new range.
    const load = ++viewLoads;
    loading = true;
    error = '';
    closeSpyStream();
    try {
      await refreshViewQuietly(true);
    } catch (reason) {
      if (load === viewLoads) error = reason instanceof Error ? reason.message : 'Could not load analytics.';
    } finally {
      if (load === viewLoads) loading = false;
    }
  }
  let latestViewWindow = '';
  let viewRequests = 0;
  /** The request that began the current window. */
  let viewWindowStart = $state(0);
  /** The newest request whose results reached the screen, for `latestViewWindow`. */
  let appliedViewRequest = 0;
  async function refreshViewQuietly(resetStream = false) {
    if (!site) return;
    // Whether a response still belongs on screen: the site, panel, range, and the dates it
    // resolves to are those of the newest request. Overlapping polls for the same dates all
    // stay valid, but after midnight a rolling range like "today" names new dates under the
    // same key, so a slow response for the old day is dropped.
    const loaded = { id: site.id, view, range: dataKey(range) };
    const shown = traffic;
    // Every request in this refresh asks for the same fixed dates, even if one starts after
    // midnight; the API reads only from/to (and compare), so this changes nothing else.
    const span = dates(range.period, site.timezone);
    const period = customPeriod(span.from, span.to);
    const focus = page.url.searchParams.get('focus');
    const requestedWindow = `${loaded.id} ${loaded.view} ${loaded.range} ${period} ${focus ?? ''}`;
    const request = ++viewRequests;
    // Leaving a window and coming back starts it afresh: requests from the earlier visit stay
    // obsolete even though their key matches again.
    if (latestViewWindow !== requestedWindow) {
      viewWindowStart = request;
      appliedViewRequest = 0;
    }
    latestViewWindow = requestedWindow;
    /** Claims the screen for this response unless it is superseded or older than what is shown. */
    const current = () => {
      if (latestViewWindow !== requestedWindow || site?.id !== loaded.id || view !== loaded.view || dataKey(range) !== loaded.range) return false;
      if (request < viewWindowStart || request < appliedViewRequest) return false;
      appliedViewRequest = request;
      return true;
    };
    if (view === 'overview') {
      const id = site.id;
      const [nextOverview, pages, referrers, nextExcluded] = await Promise.all([
        api.overview(id, { ...range, period }, shown),
        api.report(id, 'pages', period, shown),
        api.report(id, 'referrers', period, shown),
        // Only a caption: a failure must not blank the overview.
        api.excludedTraffic(id, period).catch(() => null)
      ]);
      // A newer selection (another site, range, comparison, or day) owns the page now.
      if (!current()) return;
      overview = nextOverview;
      reportWindow = { ...loaded, ...span, traffic: shown };
      excluded = nextExcluded;
      topPages = (demo ? demoReport('pages') : pages).slice(0, 5);
      topReferrers = (demo ? demoReport('referrers') : referrers).slice(0, 5);
      // A rolling preset can keep its key across local midnight. Never mix two windows.
      const cached = sites.find((item) => item.id === id)?.overview;
      const summaryDates = cached?.summaryDates;
      if (loaded.range !== sitesRange || summaryDates?.from !== span.from || summaryDates.to !== span.to) {
        sitesRange = null;
      }
      const updated = sitesRange === null ? nextOverview : { ...nextOverview, summaryDates, revenue: cached?.revenue };
      sites = sites.map((item) => item.id === id ? { ...item, overview: updated } : item);
    } else if (view === 'insights') {
      // Load sections independently so one failing query cannot blank the whole page.
      const id = site.id;
      const reconcileRevenue = revenueSettings.beginRead(id);
      const vitalsRequest = ++webVitalsRequest;
      const mapRequest = ++heatmapRequest;
      const [journeysResult, attributionResult, anomaliesResult, funnelsResult, reportsResult, aiResult, revenueResult, vitalsResult, retentionResult, heatmapResult] =
        await Promise.allSettled([
          api.journeys(id, period),
          api.attribution(id, period),
          api.anomalies(id, period),
          api.funnels(id).then(async (list) => ({
            list,
            reports: await Promise.all(list.map((funnel) => api.funnelReport(id, funnel.id, period)))
          })),
          Promise.all(
            ['landing-pages', 'exit-pages', 'sources', 'content', 'ai-referrers', 'ai-crawlers'].map(
              (type) => api.report(id, type, period)
            )
          ),
          demo ? Promise.resolve(null) : api.aiVisibility(id, period),
          demo ? Promise.resolve(null) : api.revenueAttribution(id, period),
          demo ? Promise.resolve(null) : api.webVitals(id, period, vitalsFilterFor(id)),
          demo ? Promise.resolve(null) : api.retentionCohorts(id, period),
          demo ? Promise.resolve(null) : api.heatmap(id, period, heatmapFilterFor(id))
        ]);
      if (!current()) return;
      if (mapRequest === heatmapRequest) {
        heatmapFailed = heatmapResult.status === 'rejected';
        if (heatmapResult.status === 'fulfilled') heatmap = heatmapResult.value;
        else if (revenueWindow !== viewWindowStart) heatmap = null;
      }
      retentionFailed = retentionResult.status === 'rejected';
      if (retentionResult.status === 'fulfilled') retention = retentionResult.value;
      else if (revenueWindow !== viewWindowStart) retention = null;
      // A newer filter change owns the panel; otherwise keep the last good report on failure.
      if (vitalsRequest === webVitalsRequest) {
        webVitalsFailed = vitalsResult.status === 'rejected';
        if (vitalsResult.status === 'fulfilled') webVitals = vitalsResult.value;
        else if (revenueWindow !== viewWindowStart) webVitals = null;
      }
      aiVisibility = aiResult.status === 'fulfilled' ? aiResult.value : null;
      aiVisibilityFailed = aiResult.status === 'rejected';
      revenueFailed = revenueResult.status === 'rejected';
      if (revenueResult.status === 'fulfilled') {
        revenueAttribution = revenueResult.value ? reconcileRevenue(revenueResult.value) : null;
      } else if (revenueWindow !== viewWindowStart) {
        revenueAttribution = null;
      }
      revenueWindow = viewWindowStart;
      const failed = new Set<InsightSection>();
      if (journeysResult.status === 'fulfilled') journeys = journeysResult.value;
      else {
        journeys = [];
        failed.add('journeys');
      }
      if (attributionResult.status === 'fulfilled') attribution = attributionResult.value;
      else {
        attribution = [];
        failed.add('attribution');
      }
      if (anomaliesResult.status === 'fulfilled') anomalies = anomaliesResult.value;
      else {
        anomalies = [];
        failed.add('anomalies');
      }
      if (funnelsResult.status === 'fulfilled') {
        funnels = funnelsResult.value.list;
        funnelReports = funnelsResult.value.reports;
      } else {
        funnels = [];
        funnelReports = [];
        failed.add('funnels');
      }
      if (reportsResult.status === 'fulfilled')
        [landingPages, exitPages, sources, content, aiReferrers, aiCrawlers] = reportsResult.value;
      else {
        [landingPages, exitPages, sources, content, aiReferrers, aiCrawlers] = [[], [], [], [], [], []];
        failed.add('reports');
      }
      insightFailures = failed;
    } else if (
      [
        'pages',
        'referrers',
        'countries',
        'regions',
        'cities',
        'devices',
        'browsers',
        'operating-systems',
        'campaigns'
      ].includes(view)
    )
    {
      const rows = await api.report(site.id, view, period, shown, focus);
      if (current()) report = rows;
    } else if (view === 'visitors') {
      const rows = await api.visitors(site.id, period);
      if (current()) visitors = rows;
    }
    else if (view === 'spy') {
      const [nextEvents, nextVisitors] = await Promise.all([api.events(site.id), api.visitors(site.id)]);
      if (!current()) return;
      events = nextEvents;
      if (resetStream) liveWindow = [];
      addToWindow(events);
      visitors = nextVisitors;
      if (resetStream || !source || source.readyState === EventSource.CLOSED) connectSpy();
    } else if (view === 'goals') {
      const rows = await api.goals(site.id, period);
      if (current()) goals = rows;
    }
    else if (view === 'search') {
      const id = site.id;
      const period = range.period;
      const generation = ++searchLoadGeneration;
      const changes = searchConsoleChanges;
      const status = await api.searchConsoleStatus(id);
      let reports = emptySearchReports();
      if (status.connected && status.propertyUrl) {
        const rows = await Promise.all(
          searchDimensions.map((dimension) => api.searchConsoleReport(id, dimension, period))
        );
        reports = Object.fromEntries(
          searchDimensions.map((dimension, index) => [dimension, rows[index]])
        ) as Record<SearchConsoleDimension, SearchConsoleRow[]>;
      }
      if (generation !== searchLoadGeneration || changes !== searchConsoleChanges) return;
      setSearchConsole(id, status);
      searchReportsByKey = { ...searchReportsByKey, [`${id}:${period}`]: reports };
      if (status.connected && status.propertyUrl) void loadSeo(id, period, () => current() && generation === searchLoadGeneration && changes === searchConsoleChanges);
    } else if (view === 'bing') {
      const id = site.id;
      const period = range.period;
      const generation = bumpBing(id);
      const status = await api.bingStatus(id);
      let reports = emptyBingReports();
      if (status.connected && status.siteUrl) {
        const rows = await Promise.all(bingDimensions.map((dimension) => api.bingReport(id, dimension, period)));
        reports = Object.fromEntries(bingDimensions.map((dimension, index) => [dimension, rows[index]])) as Record<
          BingDimension,
          BingRow[]
        >;
      }
      if (generation !== bingGenerations[id]) return;
      setBing(id, status);
      bingReportsByKey = { ...bingReportsByKey, [`${id}:${period}`]: reports };
      if (status.connected && status.siteUrl) void loadSeo(id, period, () => current() && generation === bingGenerations[id]);
    } else if (view === 'settings') {
      // A pending DNS record and notice belong to the site they were issued for.
      if (searchConsoleSetupSite !== site.id) {
        searchConsoleProperty = null;
        searchConsoleNotice = '';
        bingNotice = '';
        bingApiKey = '';
        bingSiteSetup = null;
        bingOp++;
        searchConsoleSetupSite = site.id;
      }
      const id = site.id;
      const changes = searchConsoleChanges;
      const generation = bumpBing(id);
      let status: SearchConsoleStatus;
      let bingStatus: BingStatus;
      collectionHealth = null;
      const settings = await Promise.all([
        api.collectionHealth(id),
        api.searchConsoleStatus(id),
        api.bingStatus(id),
        api.reportSubscriptions(id)
      ]);
      if (!current()) return;
      [collectionHealth, status, bingStatus, reportSubscriptions] = settings;
      if (changes === searchConsoleChanges) setSearchConsole(id, status);
      if (generation === bingGenerations[id]) setBing(id, bingStatus);
    }
  }
  function connectSpy() {
    closeSpyStream();
    if (!site || paused || demo || typeof EventSource === 'undefined') {
      streamState = paused ? 'paused' : 'offline';
      return;
    }
    const streamSiteId = site.id;
    streamState = 'connecting';
    const streamToken = api.accessToken;
    source = new EventSource(api.streamUrl(streamSiteId, streamToken));
    const flushStream = () => {
      streamFlushTimer = undefined;
      if (site?.id !== streamSiteId || view !== 'spy') {
        pendingStreamEvents = [];
        return;
      }
      if (!pendingStreamEvents.length) return;
      const batch = pendingStreamEvents;
      pendingStreamEvents = [];
      const seen = new Set(events.map((existing) => existing.id));
      const fresh: LiveEvent[] = [];
      for (const item of batch) {
        if (seen.has(item.id)) continue;
        seen.add(item.id);
        fresh.push(item);
      }
      if (!fresh.length) return;
      events = [...fresh.reverse(), ...events].slice(0, 100);
      addToWindow(fresh);
    };
    const receive = ({ data }: MessageEvent<string>) => {
      try {
        const item = JSON.parse(data) as LiveEvent;
        pendingStreamEvents.push(item);
        if (streamFlushTimer === undefined) {
          streamFlushTimer = window.setTimeout(flushStream, 250);
        }
      } catch {
        /* malformed event */
      }
    };
    source.onopen = () => (streamState = 'live');
    source.onmessage = receive;
    source.addEventListener('event', receive as EventListener);
    // Browsers reconnect EventSource automatically; only tear down when we mean to.
    source.onerror = () => {
      if (paused || view !== 'spy') return void source?.close();
      streamState = 'reconnecting';
      // An expired access token closes the stream for good: renew it, then reconnect.
      if (source?.readyState === EventSource.CLOSED)
        void api
          .refreshSession(streamToken)
          .then((renewed) => {
            if (!renewed) api.onUnauthorized?.();
            else if (view === 'spy' && !paused) connectSpy();
          })
          // A network or server hiccup: try the stream again shortly.
          .catch(() =>
            window.setTimeout(() => {
              if (view === 'spy' && !paused && source?.readyState === EventSource.CLOSED) connectSpy();
            }, 5000)
          );
    };
  }
  // Visitors who arrived after the page loaded aren't in `visitors` yet; describe them
  // from their latest streamed event instead.
  function selectStreamVisitor(id: string) {
    const known = visitors.find((visitor) => visitor.id === id);
    const latest = events.find((item) => item.visitorId === id);
    selectedVisitor =
      known ??
      (latest
        ? { id, country: latest.country ?? '', city: latest.city, page: latest.page, lastSeen: latest.timestamp }
        : null);
  }
  function toggleSpy() {
    paused = !paused;
    if (paused) {
      source?.close();
      streamState = 'paused';
    } else connectSpy();
  }
  function updateTheme(next: Theme) {
    theme = next;
    localStorage.setItem('slimlytics_theme', next);
    applyTheme(next);
  }
  async function saveAntiAdblock(settings: AntiAdblockSettings) {
    if (!site) return;
    const updated = await api.updateAntiAdblock(site.id, settings);
    const next = { ...updated, overview: site.overview };
    site = next;
    invalidateSnapshot();
    sites = sites.map((item) => (item.id === next.id ? { ...next, overview: item.overview } : item));
  }
  async function saveSiteIcon(settings: SiteIconSettings) {
    if (!site) return;
    const updated = await api.updateSiteIcon(site.id, settings);
    // The user may have switched sites while the favicon was fetched: only replace the active
    // site if it is still the one saved.
    invalidateSnapshot();
    sites = sites.map((item) => (item.id === updated.id ? { ...updated, overview: item.overview } : item));
    if (site?.id === updated.id) site = { ...updated, overview: site.overview };
  }
  async function saveExcludedPaths(paths: string[]) {
    if (!site) return;
    const updated = await api.updateExcludedPaths(site.id, paths);
    // Merge only this setting, so a slower save of another setting cannot undo it.
    invalidateSnapshot();
    sites = sites.map((item) => (item.id === updated.id ? { ...item, excludedPaths: updated.excludedPaths } : item));
    if (site?.id === updated.id) site = { ...site, excludedPaths: updated.excludedPaths };
  }
  async function saveHeatmapPages(paths: string[]) {
    if (!site) return;
    const updated = await api.updateHeatmapPages(site.id, paths);
    // The panel may show a page that is now off; its data is gone, so load it afresh.
    heatmapFilter = null;
    heatmap = null;
    invalidateSnapshot();
    sites = sites.map((item) => (item.id === updated.id ? { ...item, heatmapPaths: updated.heatmapPaths } : item));
    if (site?.id === updated.id) site = { ...site, heatmapPaths: updated.heatmapPaths };
  }
  async function saveInternalDomains(domains: string[]) {
    if (!site) return;
    const updated = await api.updateInternalDomains(site.id, domains);
    // Merge only this setting, so a slower save of another setting cannot undo it.
    invalidateSnapshot();
    sites = sites.map((item) => (item.id === updated.id ? { ...item, internalDomains: updated.internalDomains } : item));
    if (site?.id === updated.id) site = { ...site, internalDomains: updated.internalDomains };
  }
  async function connectSearchConsole() {
    if (!site) return;
    const { authorizationUrl } = await api.connectSearchConsole(site.id);
    location.assign(authorizationUrl);
  }
  async function syncSearchConsole() {
    if (!site) return;
    const id = site.id;
    loading = true;
    error = '';
    try {
      await api.syncSearchConsole(id, range.period);
      if (view === 'search') await refreshViewQuietly();
      else setSearchConsole(id, await api.searchConsoleStatus(id));
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not sync Search Console.';
    } finally {
      loading = false;
    }
  }
  // Property operations outlive navigation and integration changes; only the latest operation on the
  // still-selected site may show its result.
  async function addSearchConsoleProperty() {
    if (!site) return;
    const id = site.id;
    const op = ++searchConsoleOp;
    const current = () => site?.id === id && op === searchConsoleOp;
    searchConsoleChanges++;
    searchConsoleBusy = true;
    searchConsoleNotice = '';
    try {
      const property = await api.addSearchConsoleProperty(id);
      const status = await api.searchConsoleStatus(id);
      if (!current()) return;
      searchConsoleProperty = property;
      setSearchConsole(id, status);
      const automation = property.dnsAutomation;
      if (automation?.status === 'failed') {
        searchConsoleNotice = `Porkbun couldn’t add the record: ${automation.message ?? 'unknown error'}. Add it below, then verify.`;
      } else if (automation) {
        // Not awaited: the add ends (and releases its busy state) while the verify attempts run.
        // Compared by value: the stored property is a state proxy, not this object.
        const token = property.dnsRecord.value;
        void autoVerify(id, 'Google', () => searchConsoleProperty?.dnsRecord.value === token, () => searchConsoleBusy, verifySearchConsoleProperty, (text) => {
          if (site?.id === id) searchConsoleNotice = text;
        });
        return;
      }
    } catch (reason) {
      if (current())
        searchConsoleNotice = reason instanceof Error ? reason.message : 'Could not add the property.';
    } finally {
      finishSearchConsoleChange(op);
    }
  }
  async function verifySearchConsoleProperty(): Promise<boolean> {
    if (!site) return false;
    const id = site.id;
    const period = range.period;
    const op = ++searchConsoleOp;
    const current = () => site?.id === id && op === searchConsoleOp;
    searchConsoleChanges++;
    searchConsoleBusy = true;
    searchConsoleNotice = '';
    try {
      let verified: { propertyUrl: string };
      try {
        verified = await api.verifySearchConsoleProperty(id);
      } catch (reason) {
        if (current())
          searchConsoleNotice = reason instanceof Error ? reason.message : 'Could not verify the property.';
        return false;
      }
      // Verification is saved; a failed first sync must not leave the card in the setup state.
      if (current()) {
        searchConsoleProperty = null;
        const previous = searchConsoleBySite[id];
        if (previous) setSearchConsole(id, { ...previous, propertyUrl: verified.propertyUrl, lastError: null });
        searchConsoleNotice = 'Verified. Syncing search data…';
      }
      try {
        await api.syncSearchConsole(id, period);
        if (current())
          searchConsoleNotice = 'Verified and synced. New properties can take a few days to show data.';
      } catch (reason) {
        if (current())
          searchConsoleNotice = `Verified, but the first sync failed: ${
            reason instanceof Error ? reason.message : 'unknown error'
          }. Try Sync now.`;
      }
      return true;
    } finally {
      finishSearchConsoleChange(op);
    }
  }
  /**
   * Ends an integration change. Loads that overlapped it are discarded, whichever site they were
   * for, so always reload what is shown. `op` is omitted by disconnect, which supersedes every op.
   */
  function finishSearchConsoleChange(op?: number) {
    searchConsoleChanges++;
    if (op === undefined || op === searchConsoleOp) searchConsoleBusy = false;
    if (site && (view === 'search' || view === 'settings')) void refreshViewQuietly().catch(() => {});
  }
  async function disconnectSearchConsole() {
    if (!site || !confirm('Disconnect Search Console and remove its cached metrics?')) return;
    const id = site.id;
    searchConsoleOp++;
    searchConsoleChanges++;
    try {
      await api.disconnectSearchConsole(id);
      if (site?.id === id) {
        searchConsoleProperty = null;
        searchConsoleNotice = '';
      }
    } finally {
      finishSearchConsoleChange();
    }
  }
  /** Drops a site's cached Bing reports after a sync and reloads the one on screen. */
  async function bingSynced(id: string) {
    // Loads that started before the sync finished must not repopulate the cache with old reports.
    bumpBing(id);
    bingReportsByKey = Object.fromEntries(
      Object.entries(bingReportsByKey).filter(([key]) => !key.startsWith(`${id}:`))
    );
    if (site?.id === id && view === 'bing') return refreshViewQuietly();
    const generation = bingGenerations[id];
    const status = await api.bingStatus(id);
    if (generation === bingGenerations[id]) setBing(id, status);
  }
  /** Sends the browser to Bing's sign-in; it returns to /app with a code. */
  async function signInToBing() {
    if (!site || bingPending[site.id]) return;
    const id = site.id;
    bingNotice = '';
    // Pending until the browser leaves for Bing, so a second click cannot start a competing sign-in.
    setBingPending(id, true);
    try {
      const { authorizationUrl, state } = await api.startBingOAuth(id);
      try {
        sessionStorage.setItem(bingOAuthKey, JSON.stringify({ siteId: id, state }));
      } catch {
        bingNotice = 'Bing sign-in needs browser storage; allow it for this site, or use an API key.';
        setBingPending(id, false);
        return;
      }
      location.assign(authorizationUrl);
    } catch (reason) {
      setBingPending(id, false);
      if (site?.id === id) bingNotice = reason instanceof Error ? reason.message : 'Could not start the Bing sign-in.';
    }
  }
  /**
   * Finishes a Bing sign-in that returned to /app. Returns false when the code is not ours (no
   * pending Bing sign-in in this tab), leaving the URL to the other handlers.
   */
  async function finishBingOAuth(): Promise<boolean> {
    let pending: { siteId: string; state: string } | null = null;
    try {
      pending = JSON.parse(sessionStorage.getItem(bingOAuthKey) ?? 'null');
      sessionStorage.removeItem(bingOAuthKey);
    } catch { /* storage unavailable */ }
    if (!pending?.siteId || !pending.state) return false;
    const params = page.url.searchParams;
    const code = params.get('code');
    const returned = params.get('state');
    let notice: string;
    if (!code) {
      notice = params.get('error') === 'access_denied' ? 'Bing sign-in was cancelled.' : 'Bing sign-in failed. Try again.';
    } else if (returned !== null && returned !== pending.state) {
      // Bing does not document echoing state, so a callback without it is completed with this
      // tab's stored state; the server's single-use state and PKCE verifier bind the code to the
      // attempt. A state that is present must match, though.
      notice = 'That Bing sign-in did not match the one started here. Try again.';
    } else {
      setBingPending(pending.siteId, true);
      try {
        const status = await api.completeBingOAuth(pending.siteId, code, pending.state);
        setBing(pending.siteId, status);
        notice = status.siteUrl
          ? 'Connected to Bing. Use Sync now to load search data.'
          : `Connected to Bing. ${site?.domain ?? 'This site'} isn’t in your Bing account yet; add it below.`;
      } catch (reason) {
        notice = reason instanceof Error ? reason.message : 'Could not finish the Bing sign-in.';
      } finally {
        setBingPending(pending.siteId, false);
        bumpBing(pending.siteId);
      }
    }
    // Keep the notice through the settings load, which clears notices for a newly shown site.
    searchConsoleSetupSite = pending.siteId;
    bingSiteSetup = null;
    bingNotice = notice;
    await goto(appHref(pending.siteId, 'settings', range), { replaceState: true });
    return true;
  }
  /**
   * After Porkbun adds a verification record, keeps asking the provider to verify it while DNS
   * catches up. Stops when verified, when `active` turns false (the setup was replaced, the site
   * changed, or the user verified by hand), or after about four minutes.
   */
  // Set when this dashboard is torn down (e.g. navigating to /account), which ends any
  // automatic verification it started.
  let destroyed = false;
  onDestroy(() => {
    destroyed = true;
  });
  async function autoVerify(
    id: string,
    provider: string,
    active: () => boolean,
    busy: () => boolean,
    verify: () => Promise<boolean>,
    say: (text: string) => void
  ) {
    const waiting = `Added the DNS record in Porkbun. Waiting for ${provider} to see it…`;
    for (const seconds of [5, 10, 15, 20, 30, 45, 60, 60]) {
      say(waiting);
      await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
      if (destroyed || site?.id !== id || !active()) return;
      // A verify the user started is still running: let it finish, and try on the next tick.
      if (busy()) continue;
      if (await verify()) return;
      if (destroyed || site?.id !== id || !active()) return;
    }
    // A verify the user started is still running; it reports its own outcome.
    if (destroyed || busy() || site?.id !== id || !active()) return;
    say(`Porkbun has the record, but ${provider} can’t see it yet. DNS can take a while; click Verify in a few minutes.`);
  }
  async function addBingSite() {
    if (!site || bingPending[site.id]) return;
    const id = site.id;
    const version = bingVersions[id];
    setBingPending(id, true);
    bingNotice = '';
    try {
      const setup = await api.addBingSite(id);
      // Records from before a reconnect or disconnect belong to the old connection.
      if (site?.id !== id || bingVersions[id] !== version) return;
      if (!setup.verified) {
        bingSiteSetup = setup;
        const automation = setup.dnsAutomation;
        if (automation?.status === 'failed') {
          bingNotice = `Porkbun couldn’t add the record: ${automation.message ?? 'unknown error'}. Add it below, then verify.`;
        } else if (automation) {
          // Not awaited: the add is done, so its busy state ends while the verify attempts run.
          // Compared by value: the stored setup is a state proxy, not this object.
          const record = setup.dnsRecord.fqdn;
          void autoVerify(id, 'Bing', () => bingSiteSetup?.dnsRecord.fqdn === record, () => Boolean(bingPending[id]), verifyBingSite, (text) => {
            if (site?.id === id) bingNotice = text;
          });
        }
        return;
      }
      // Bing already had it verified, so the connection is matched: load its data.
      finishBingChange(id);
      bingNotice = 'Already verified in Bing. Syncing search data…';
      try {
        await api.syncBing(id);
        await bingSynced(id);
        if (site?.id === id) bingNotice = 'Connected and synced.';
      } catch (reason) {
        if (site?.id === id)
          bingNotice = `Connected, but the first sync failed: ${reason instanceof Error ? reason.message : 'unknown error'}. Try Sync now.`;
      }
    } catch (reason) {
      if (site?.id === id) bingNotice = reason instanceof Error ? reason.message : 'Could not add the site to Bing.';
    } finally {
      setBingPending(id, false);
    }
  }
  async function verifyBingSite(): Promise<boolean> {
    if (!site || bingPending[site.id]) return false;
    const id = site.id;
    setBingPending(id, true);
    bingNotice = '';
    try {
      try {
        await api.verifyBingSite(id);
      } catch (reason) {
        if (site?.id === id) bingNotice = reason instanceof Error ? reason.message : 'Could not verify the site.';
        return false;
      }
      // The connection now has its Bing site: reload its status (a failed verify keeps the records).
      finishBingChange(id);
      if (site?.id === id) bingNotice = 'Verified. Syncing search data…';
      try {
        await api.syncBing(id);
        await bingSynced(id);
        if (site?.id === id) bingNotice = 'Verified and synced. New sites can take a couple of days to show data in Bing.';
      } catch (reason) {
        if (site?.id === id)
          bingNotice = `Verified, but the first sync failed: ${reason instanceof Error ? reason.message : 'unknown error'}. Try Sync now.`;
      }
      return true;
    } finally {
      setBingPending(id, false);
    }
  }
  async function connectBing(event: SubmitEvent) {
    event.preventDefault();
    if (!site || !bingApiKey.trim() || bingPending[site.id]) return;
    const id = site.id;
    const op = ++bingOp;
    const current = () => site?.id === id && op === bingOp;
    const version = (bingVersions[id] = (bingVersions[id] ?? 0) + 1);
    const latest = () => bingVersions[id] === version;
    bumpBing(id);
    setBingPending(id, true);
    bingNotice = '';
    try {
      const status = await api.connectBing(id, bingApiKey.trim());
      if (!latest()) return;
      setBing(id, status);
      if (current()) bingApiKey = '';
      if (status.siteUrl) {
        if (current()) bingNotice = 'Connected. Syncing search data…';
        await api.syncBing(id);
        if (!latest()) return;
        await bingSynced(id);
        if (current()) bingNotice = 'Connected and synced.';
      }
    } catch (reason) {
      if (current()) bingNotice = reason instanceof Error ? reason.message : 'Could not connect Bing Webmaster Tools.';
    } finally {
      // Loads that overlapped the change may hold an older status.
      finishBingChange(id);
      setBingPending(id, false);
    }
  }
  async function syncBing() {
    if (!site) return;
    const id = site.id;
    loading = true;
    error = '';
    bingNotice = '';
    try {
      await api.syncBing(id);
      await bingSynced(id);
    } catch (reason) {
      // A sync started on another site must not report into this one.
      if (site?.id === id) {
        const message = reason instanceof Error ? reason.message : 'Could not sync Bing Webmaster Tools.';
        error = message;
        // Shown in the settings card too, where the last successful sync time would otherwise mislead.
        bingNotice = `Sync failed: ${message}`;
      }
    } finally {
      if (site?.id === id) loading = false;
    }
  }
  async function disconnectBing() {
    if (!site || bingPending[site.id] || !confirm('Disconnect Bing Webmaster Tools and remove its cached metrics?')) return;
    const id = site.id;
    const op = ++bingOp;
    const version = (bingVersions[id] = (bingVersions[id] ?? 0) + 1);
    bumpBing(id);
    setBingPending(id, true);
    try {
      await api.disconnectBing(id);
      if (bingVersions[id] === version) setBing(id, { configured: true, connected: false });
      if (site?.id === id && op === bingOp) bingNotice = '';
    } catch (reason) {
      if (site?.id === id && op === bingOp)
        bingNotice = `Could not disconnect: ${reason instanceof Error ? reason.message : 'request failed'}. Bing is still connected.`;
    } finally {
      finishBingChange(id);
      setBingPending(id, false);
    }
  }
  async function createBrief(event: SubmitEvent) {
    event.preventDefault();
    if (!site || !briefName.trim() || !briefWebhook.trim()) return;
    const created = await api.createReportSubscription(site.id, {
      name: briefName.trim(), webhookUrl: briefWebhook.trim(), frequency: briefFrequency,
      anomalyOnly: briefAnomaliesOnly, enabled: true
    });
    newSigningSecret = created.signingSecret ?? '';
    reportSubscriptions = [...reportSubscriptions, created];
    briefWebhook = '';
  }
  async function toggleBrief(subscription: ReportSubscription) {
    if (!site) return;
    const updated = await api.updateReportSubscription(site.id, {
      ...subscription, enabled: !subscription.enabled
    });
    reportSubscriptions = reportSubscriptions.map((item) => item.id === updated.id ? updated : item);
  }
  async function deliverBrief(subscription: ReportSubscription) {
    if (!site) return;
    await api.deliverReportSubscription(site.id, subscription.id);
    reportSubscriptions = await api.reportSubscriptions(site.id);
  }
  async function deleteBrief(subscription: ReportSubscription) {
    if (!site || !confirm(`Delete ${subscription.name}?`)) return;
    await api.deleteReportSubscription(site.id, subscription.id);
    reportSubscriptions = reportSubscriptions.filter((item) => item.id !== subscription.id);
  }
  async function rotateServerKey() {
    if (!site || !confirm('Rotate the server ingestion key? Existing log shippers will stop working.')) return;
    const result = await api.rotateServerKey(site.id);
    site = { ...site, serverWriteKey: result.serverWriteKey };
    invalidateSnapshot();
    sites = sites.map((item) => item.id === site?.id ? { ...item, serverWriteKey: result.serverWriteKey } : item);
  }
  async function addGoal() {
    if (!site || !goalName || !goalTarget) return;
    const goal = await api.createGoal(site.id, { name: goalName, target: goalTarget, type: 'event' });
    goals = [...goals, goal];
    newGoal = false;
    goalName = '';
    goalTarget = '';
  }
  async function addSite() {
    if (!siteName.trim() || !siteDomain.trim()) return;
    siteError = '';
    const first = sites.length === 0;
    try {
      const raw = siteDomain.trim().replace(/\/$/, '');
      const origin = /^https?:\/\//i.test(raw) ? new URL(raw).origin : `https://${raw}`;
      const domain = new URL(origin).host;
      const created = await api.createSite({
        name: siteName.trim(),
        domain,
        allowedOrigins: [origin]
      });
      if (first) trackActivation('first_site_added');
      const overview = await api.overview(created.id, range);
      invalidateSnapshot();
      // A background refresh may already have listed it.
      sites = [...sites.filter((item) => item.id !== created.id), { ...created, overview }];
      void refreshBillingQuietly();
      newSite = false;
      siteName = '';
      siteDomain = '';
      await goto(appHref(created.id, 'overview', range));
    } catch (reason) {
      siteError = reason instanceof Error ? reason.message : 'Could not create site.';
    }
  }
  async function downloadCsv() {
    if (!site) return;
    try {
      const blob = await api.downloadExport(site.id, range.period);
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = `${site.domain}-events.csv`;
      anchor.click();
      URL.revokeObjectURL(url);
    } catch (reason) {
      error = reason instanceof Error ? reason.message : 'Could not export events.';
    }
  }
  let siteSort = $state<'visitors' | 'change' | 'name' | 'opportunity'>('visitors');
  // Layout and revenue visibility are display preferences, remembered in this browser only.
  let portfolioLayout = $state<PortfolioLayout>('cards');
  let showRevenue = $state(true);
  $effect(() => {
    portfolioLayout = localStorage.getItem('slimlytics_portfolio_layout') === 'table' ? 'table' : 'cards';
    showRevenue = localStorage.getItem('slimlytics_portfolio_revenue') !== 'hidden';
  });
  function chooseLayout(next: PortfolioLayout) {
    portfolioLayout = next;
    localStorage.setItem('slimlytics_portfolio_layout', next);
  }
  function toggleRevenue() {
    showRevenue = !showRevenue;
    localStorage.setItem('slimlytics_portfolio_revenue', showRevenue ? 'shown' : 'hidden');
  }
  // Where the measured site lives, for "open page in a new tab" links on path reports.
  const iconDimensions: IconDimension[] = ['countries', 'devices', 'browsers', 'operating-systems'];
  const siteOrigin = $derived(site ? (site.allowedOrigins?.[0] ?? `https://${site.domain}`) : undefined);
  // Totals and cards both read the filtered set, so they always describe the same sites.
  const shownSites = $derived(filterPortfolio(sites, portfolio, portfolioFilter));
  const totals = $derived(portfolioTotals(shownSites.map((item) => item.overview)));
  const activeSites = $derived(shownSites.filter((item) => (item.overview?.visitors ?? 0) > 0).length);
  const unavailableSites = $derived(shownSites.filter((item) => !item.overview).length);
  const shownRows = $derived(comparisonRows(shownSites));
  const canOpportunity = $derived(opportunityAvailable(shownRows));
  const anyRevenue = $derived(shownRows.some((row) => row.revenue.length > 0));
  const sortedSites = $derived(
    siteSort === 'opportunity' && canOpportunity
      ? pinFirst(sortRows(shownRows, 'opportunity', 'desc').map((row) => row.site), portfolio.favorites)
      : pinFirst([...shownSites].sort((a, b) => {
      if (siteSort === 'name') return a.name.localeCompare(b.name);
      if (siteSort === 'change')
        return Math.abs(b.overview?.change ?? 0) - Math.abs(a.overview?.change ?? 0);
      return (b.overview?.visitors ?? 0) - (a.overview?.visitors ?? 0) || a.name.localeCompare(b.name);
    }), portfolio.favorites)
  );
</script>

{#snippet seoTaskPanel(id: string, source: 'google' | 'bing')}
  {@const tasks = seoTasksBySite[id]}
  {#if tasks}
    <SeoTasks
      tasks={tasks.filter((task) => task.source === source)}
      canEdit={seoEditable[id] === true}
      onrefresh={() => refreshSeoTasks(id)}
      onaction={(task, update) => updateSeoTask(id, task, update)}
      loadDetail={(task) => api.seoTask(id, task.id)}
    />
  {:else if tasks === null}
    <p>SEO tasks unavailable.</p>
  {/if}
{/snippet}

<svelte:head>
  <title
    >{site
      ? `${nav.find((item) => item.id === view)?.label ?? 'Overview'} · ${site.domain}`
      : 'All sites'} · Slimlytics</title
  >
</svelte:head>

{#if ready}
  <div class="app-shell">
    <aside class:open={menuOpen} aria-label="Primary navigation">
      <div class="sidebar-brand">
        <a class="brand" href={appHref(null, null, range)}>
          <img class="mascot-logo" src="/images/mascot/meerkat-logo.webp" width="38" height="38" alt="" /><strong>Slimlytics</strong>
        </a>
        <button class="icon-button close-menu" aria-label="Close menu" onclick={() => (menuOpen = false)}
          ><X /></button
        >
      </div>
      <a class="site-picker" href={appHref(null, null, range)} aria-label="All sites">
        {#if site}<SiteIcon {site} {apiBase} />{:else}<span class="site-avatar">ALL</span>{/if}
        <span
          ><small>{site ? 'Current site' : 'Workspace'}</small><strong
            >{site?.name ?? 'All sites'}</strong
          ></span
        ><ChevronDown size={15} aria-hidden="true" />
      </a>
      {#if site}
        <nav>
          {#each nav as item}
            <a
              class:active={view === item.id}
              href={appHref(site.id, item.id, range)}
              aria-current={view === item.id ? 'page' : undefined}
              ><item.icon size={17} aria-hidden="true" /><span>{item.label}</span>{#if item.id === 'spy'}<i
                ></i
              >{/if}</a
            >
          {/each}
        </nav>
      {:else}
        <nav>
          <a class="active" href={appHref(null, null, range)} aria-current="page"
            ><LayoutDashboard size={17} aria-hidden="true" />All sites</a
          >
        </nav>
      {/if}
      <div class="sidebar-foot">
        <div class="online">
          <span></span
          >{sites.reduce((sum, current) => sum + (current.overview?.currentOnline ?? 0), 0)} online
          now
        </div>
        <a class="sidebar-link" href="/account"><KeyRound size={16} aria-hidden="true" />Account</a>
        {#if isAdmin}
          <a class="sidebar-link" href="/admin"><ShieldCheck size={16} aria-hidden="true" />Admin</a>
        {/if}
        <button onclick={() => void logout()}><LogOut size={16} />Sign out</button>
        <a class="geo-credit" href="https://db-ip.com" target="_blank" rel="noopener noreferrer"
          >IP geolocation by DB-IP</a
        >
      </div>
    </aside>
    {#if menuOpen}
      <button class="scrim" aria-label="Close menu" onclick={() => (menuOpen = false)}></button>
    {/if}
    <main id="main" class="workspace">
      <header class="topbar">
        <button class="icon-button menu-button" aria-label="Open menu" onclick={() => (menuOpen = true)}
          ><Menu /></button
        >
        <div>
          <p class="breadcrumb">{site ? site.domain : 'Workspace'} <span>/</span></p>
          <h1>{site ? (nav.find((item) => item.id === view)?.label ?? 'Overview') : 'All sites'}</h1>
        </div>
        <div class="top-actions">
          {#snippet compareControl()}
            <label class="date-picker compare-picker"
              ><select
                aria-label="Compare with"
                value={range.compare}
                onchange={(event) => changeRange({ ...range, compare: event.currentTarget.value as DateRange['compare'] })}
                >{#each compareOptions(range.period) as option}<option value={option.value}>{option.label}</option>{/each}</select
              ></label
            >
          {/snippet}
          <DateRangePicker
            period={range.period}
            {today}
            onchange={(period) => changeRange({ ...range, period })}
            narrowExtra={isSingleDay(range.period) ? compareControl : undefined}
          />
          {#if isSingleDay(range.period)}{@render compareControl()}{/if}
          {#if followsTraffic}<TrafficViewSwitch value={traffic} onchange={changeTraffic} />{/if}
          <button class="icon-button" aria-label="Notifications"><Bell size={18} /></button>
          <a class="avatar" href="/account" aria-label="Account">{initials || 'ME'}</a>
        </div>
      </header>
      {#if error && (site || !sitesFailed) && !sessionExpired}
        <div class="alert page-alert" role="alert">
          <span>{error}</span><button onclick={() => void (site ? loadView() : loadSites())}>Retry</button>
        </div>
      {/if}
      {#if traffic !== 'human' && followsTraffic}
        <div class="alert page-alert traffic-alert" role="status">
          <span><strong>Not just people.</strong> {TRAFFIC_VIEW_NOTICE[traffic]}</span><button onclick={() => changeTraffic('human')}>Show people only</button>
        </div>
      {/if}
      {#if site && attentionFocus && (view === 'pages' || view === 'referrers' || view === 'devices')}
        <div class="alert page-alert" role="status">
          <span><strong>From Needs attention:</strong> Filtered by {attentionFocus.dimension} <code>{attentionFocus.value}</code>. <a href={appHref(site.id, view, range)}>Clear filter</a></span>
        </div>
      {/if}
      {#if !site && workspace !== 'ready' && workspace !== 'empty' && !(workspace === 'error' && staleAt)}
        <WorkspaceState status={workspace} {error} onretry={() => void loadSites()} onadd={() => (newSite = true)} />
      {:else if loading && site}
        <div class="loading" role="status"><span></span><p>Loading analytics…</p></div>
      {:else if !site}
        {#if workspace === 'error' && staleAt}
          <WorkspaceState status="error" {error} {staleAt} onretry={() => void loadSites()} onadd={() => (newSite = true)} />
        {/if}
        <section class="page-head">
          <div>
            <p class="eyebrow">Portfolio pulse</p>
            <h2>Your sites at a glance</h2>
            <p class="muted">Traffic across {portfolioFilter === 'all' ? 'all' : 'selected'} properties {periodText(range.period)}.</p>
          </div>
          <button class="primary" onclick={() => (newSite = true)}><Plus size={16} /> Add site</button>
        </section>
        {#if billingNotice}<p class="success-message billing-notice" role="status">{billingNotice}</p>{/if}
        {#if planNotice}
          <div class="alert page-alert plan-alert" class:warn={planNotice.tone === 'warn'} role="status">
            <span>{planNotice.text}</span><a href="/account#plan">View plan</a>
          </div>
        {/if}
        {#if sites.length}
          <section class="portfolio-summary" class:pending={summariesPending} aria-label="Workspace totals" aria-busy={summariesPending}>
            <div>
              <span class="label"><Users size={15} aria-hidden="true" /> Visitors</span>
              <strong>{summariesPending ? '—' : compactNumber(totals.visitors)}</strong>
              {#if !summariesPending}<ChangeBadge change={totals.change} label={compareText(range, today)} />{/if}
            </div>
            <div>
              <span class="label"><FileText size={15} aria-hidden="true" /> Page views</span>
              <strong>{summariesPending ? '—' : compactNumber(totals.pageViews)}</strong>
              <small>{totals.visitors ? (totals.pageViews / totals.visitors).toFixed(1) : '0'} per visitor</small>
            </div>
            <div>
              <span class="label"><Radio size={15} aria-hidden="true" /> Online now</span>
              <strong>{summariesPending ? '—' : totals.online}</strong>
              <small>across {shownSites.length} {shownSites.length === 1 ? 'site' : 'sites'}</small>
            </div>
            <div>
              <span class="label"><Layers size={15} aria-hidden="true" /> Active sites</span>
              <strong>{summariesPending ? '—' : activeSites}<span class="of">/{shownSites.length}</span></strong>
              <small>with visits {periodText(range.period)}</small>
            </div>
          </section>
          {#if unavailableSites && !summariesPending}
            <p class="rollup-note" role="status">
              Totals exclude {unavailableSites}
              {unavailableSites === 1 ? 'site whose stats' : 'sites whose stats'} couldn’t load.
              {#if !sitesFailed}<button onclick={() => void loadSites()}>Retry</button>{/if}
            </p>
          {/if}
          {#if !sitesFailed}
            <WorkspaceState
              status="ready"
              {error}
              trackingWarning={needsTrackingWarning(shownSites, summariesPending)}
              onretry={() => void loadSites()}
              onadd={() => (newSite = true)}
            />
          {/if}
        {/if}
        {#if portfolioError}<p class="rollup-note" role="status">{portfolioError}</p>{/if}
        {#if sites.length && !demo}
          <AttentionPanel
            load={(days, sort) => api.attention(days, sort)}
            siteIds={shownSites.map((item) => item.id)}
            membershipKey={sites.map((item) => item.id).sort().join(',')}
          />
        {/if}
        {#if sites.length || portfolioReady}
          <div class="rollup-toolbar">
            <h3>Sites</h3>
            {#if portfolioReady}
            <PortfolioControls
              {sites}
              {portfolio}
              filter={portfolioFilter}
              onfilter={choosePortfolio}
              onsave={saveGroup}
              ondelete={deleteGroup}
              onbrand={demo ? undefined : (id) => (brandingId = id)}
            />
            {#if brandingGroup}
              {#key brandingGroup.id}
                <PortfolioBranding group={brandingGroup} {api} onchange={() => void loadPortfolio()} onclose={() => (brandingId = null)} />
              {/key}
            {/if}
            {/if}
            {#if sites.length}
            <ViewToggle value={portfolioLayout} onchange={chooseLayout} />
            {#if anyRevenue}
              <button type="button" class="secondary revenue-toggle" aria-pressed={showRevenue} onclick={toggleRevenue}
                >{showRevenue ? 'Hide revenue' : 'Show revenue'}</button
              >
            {/if}
            {#if portfolioLayout === 'cards'}
            <label class="sort-picker"
              ><span>Sort by</span><select bind:value={siteSort}
                ><option value="visitors">Most visitors</option><option value="change"
                  >Biggest change</option
                >{#if canOpportunity}<option value="opportunity">Most visitors lost</option>{/if}<option value="name">Name</option></select
              ></label
            >
            {/if}
            {/if}
          </div>
        {/if}
        {#if sites.length && portfolioLayout === 'table'}
          {#if summariesPending}
            <p class="rollup-note" role="status">Loading site stats…</p>
          {:else if shownSites.length}
            <div class="comparison-view">
              <OverlayChart sites={shownSites} />
              <ComparisonTable sites={shownSites} {range} showRevenue={showRevenue} pinned={portfolio.favorites} />
            </div>
          {:else}
            <p class="rollup-note">No sites in this view yet.</p>
          {/if}
        {:else if sites.length}
          <div class="site-grid rollup-grid">
            {#each sortedSites as item (item.id)}
              <div class="pinnable-card">
                <SiteCard site={item} {range} {apiBase} {showRevenue} pending={summariesPending && !item.overview} />
                {#if portfolioReady}
                <PinToggle
                  disabled={pendingPins.includes(item.id)}
                  name={item.name}
                  pinned={portfolio.favorites.includes(item.id)}
                  ontoggle={() => void togglePin(item.id)}
                />
                {/if}
              </div>
            {:else}
              <p class="rollup-note">No sites in this view yet.</p>
            {/each}
            <button class="add-site-card" onclick={() => (newSite = true)}>
              <span><Plus size={20} aria-hidden="true" /></span>
              <strong>Add a site</strong>
              <small>Start measuring another property</small>
            </button>
          </div>
        {:else if workspace === 'empty'}
          <WorkspaceState status="empty" {error} onretry={() => void loadSites()} onadd={() => (newSite = true)} />
        {/if}
        {#if newSite}
          <div class="modal-backdrop" role="presentation"
            ><form
              class="modal"
              onsubmit={(event) => {
                event.preventDefault();
                void addSite();
              }}
              ><div class="panel-head">
                <h2>Add a site</h2>
                <button
                  type="button"
                  class="icon-button"
                  onclick={() => (newSite = false)}
                  aria-label="Close add site dialog"><X /></button
                >
              </div>
              <label>Site name<input bind:value={siteName} required placeholder="My website" /></label
              ><label
                >Domain<input bind:value={siteDomain} required placeholder="example.com" /></label
              >{#if siteError}<div class="alert" role="alert">{siteError}</div>{/if}<p class="muted">
                HTTPS will be used as the initial allowed tracking origin.
              </p>
              <div class="modal-actions">
                <button type="button" class="secondary" onclick={() => (newSite = false)}>Cancel</button
                ><button class="primary">Create site</button>
              </div></form
            ></div
          >
        {/if}
      {:else if view === 'overview' && overview}
        {#if site && reportWindow && reportWindow.id === site.id && reportWindow.range === dataKey(range) && reportWindow.traffic === traffic}
          {#key site.id}<MilestoneReport {site} {overview} period={reportWindow} brands={brandsForSite(portfolio.groups, site.id)} loadBrand={(id) => api.portfolioBrand(id)} />{/key}
        {/if}
        {#if excluded && excluded.total > 0}
          <p class="excluded-note muted">
            {traffic === 'human' ? 'Not counted' : 'Included here'}: {excluded.total.toLocaleString()} automated
            {excluded.total === 1 ? 'event' : 'events'} flagged by bot detection ({excluded.byReason
              .map((row) => `${row.events.toLocaleString()} ${BOT_REASON_LABELS[row.reason] ?? row.reason}`)
              .join(', ')}).
          </p>
        {/if}
        <section class="metric-grid overview-metrics" aria-label="Key metrics">
          <article class="metric-card featured">
            <div><small>Visitors</small><Users size={17} aria-hidden="true" /></div>
            <strong>{overview.visitors.toLocaleString()}</strong>
            <ChangeBadge change={overview.change} label={compareText(range, today)} />
            {#if overview.previousVisitors !== undefined}
              <span class="metric-note">{overview.previousVisitors.toLocaleString()} {compareText(range, today)}</span>
            {/if}
          </article>
          <article class="metric-card">
            <div><small>Sessions</small><Activity size={17} aria-hidden="true" /></div>
            <strong>{overview.sessions.toLocaleString()}</strong>
            <span class="metric-note"
              >{overview.visitors ? (overview.sessions / overview.visitors).toFixed(1) : '0'} per visitor</span
            >
          </article>
          <article class="metric-card">
            <div><small>Page views</small><FileText size={17} aria-hidden="true" /></div>
            <strong>{overview.pageViews.toLocaleString()}</strong>
            <span class="metric-note"
              >{overview.sessions ? (overview.pageViews / overview.sessions).toFixed(1) : '0'} per session</span
            >
          </article>
          <article class="metric-card">
            <div><small>Bounce rate</small><Gauge size={17} aria-hidden="true" /></div>
            <strong>{Math.round(overview.bounceRate)}%</strong>
            <span class="metric-meter" aria-hidden="true"><i style={`width:${Math.min(100, overview.bounceRate)}%`}></i></span>
            <span class="metric-note">single-page sessions</span>
          </article>
          <article class="metric-card">
            <div><small>Avg. visit</small><Timer size={17} aria-hidden="true" /></div>
            <strong>{duration(overview.avgDuration)}</strong>
            <span class="metric-note">per session</span>
          </article>
          <article class="metric-card" class:live-now={overview.currentOnline > 0}>
            <div><small>Online now</small><Radio size={17} aria-hidden="true" /></div>
            <strong>{overview.currentOnline}</strong>
            <a class="metric-note metric-link" href={appHref(site.id, 'spy', range)}
              >{overview.currentOnline ? 'Watch live' : 'Open Spy'} <ArrowRight size={12} aria-hidden="true" /></a
            >
          </article>
        </section>
        <section class="panel chart-panel">
          <div class="panel-head">
            <div>
              <p class="eyebrow">Traffic volume</p>
              <h2>Visitors & page views</h2>
            </div>
            <div class="legend" aria-hidden="true">
              <span><i class="visitors"></i>Visitors</span><span><i class="views"></i>Page views</span
              >{#if overview.hourly}<span><i class="previous"></i>Visitors {compareText(range, today).replace(' at this time', '').replace('vs. ', '')}</span>{/if}
            </div>
          </div>
          <TrafficChart trend={overview.trend} hourly={overview.hourly} compareLabel={compareText(range, today).replace(' at this time', '')} />
        </section>
        <div class="two-col">
          <ReportTable
            title="Top pages"
            rows={topPages}
            moreHref={appHref(site.id, 'pages', range)}
            pageOrigin={siteOrigin}
          />
          <ReportTable
            title="Top referrers"
            rows={topReferrers}
            moreHref={appHref(site.id, 'referrers', range)}
            linkHosts
          />
        </div>
      {:else if view === 'spy'}
        <SpyView
          {events}
          windowEvents={liveWindow}
          {visitors}
          {streamState}
          bind:filter={spyFilter}
          pageOrigin={siteOrigin}
          onToggle={toggleSpy}
          onSelect={selectStreamVisitor}
        />
      {:else if view === 'insights'}
        <InsightsView
          {attribution}
          {journeys}
          {anomalies}
          {funnelReports}
          {landingPages}
          {exitPages}
          {sources}
          {content}
          {aiReferrers}
          {aiCrawlers}
          pageOrigin={siteOrigin}
          failed={insightFailures}
          retry={() => void loadView()}
        />
        {#if aiVisibility}
          <AiVisibility report={aiVisibility} />
        {:else if aiVisibilityFailed}
          <div class="insight-error" role="alert">
            AI visibility could not be loaded.
            <button class="secondary button" onclick={() => void loadView()}>Retry</button>
          </div>
        {/if}
        {#if (revenueAttribution || revenueFailed) && site && revenueWindow === viewWindowStart}
          {@const revenueSite = site.id}
          <RevenueAttribution
            report={revenueAttribution}
            canEdit={revenueAttribution?.canEdit ?? false}
            loadFailed={revenueFailed}
            onRetry={() => void loadView()}
            onToggle={async (enabled) => {
              await api.setRevenueAttribution(revenueSite, enabled);
              revenueSettings.saved(revenueSite, enabled);
              if (site?.id === revenueSite && revenueAttribution) revenueAttribution = { ...revenueAttribution, enabled };
            }}
          />
          {#if revenueAttribution}
            {#key revenueSite}
              <StripeRevenue
                load={() => api.stripeRevenue(revenueSite)}
                onConnect={(signingSecret, liveMode) => api.connectStripeRevenue(revenueSite, signingSecret, liveMode)}
                onDisconnect={() => api.disconnectStripeRevenue(revenueSite)}
                apiOrigin={api.apiOrigin}
              />
              <StripeRevenue
                provider="paddle"
                load={() => api.providerRevenue('paddle', revenueSite)}
                onConnect={(secretKey, liveMode) => api.connectProviderRevenue('paddle', revenueSite, secretKey, liveMode)}
                onDisconnect={() => api.disconnectProviderRevenue('paddle', revenueSite)}
                apiOrigin={api.apiOrigin}
              />
              <StripeRevenue
                provider="lemonsqueezy"
                load={() => api.providerRevenue('lemonsqueezy', revenueSite)}
                onConnect={(secret, liveMode) => api.connectProviderRevenue('lemonsqueezy', revenueSite, secret, liveMode)}
                onDisconnect={() => api.disconnectProviderRevenue('lemonsqueezy', revenueSite)}
                apiOrigin={api.apiOrigin}
              />
              <StripeRevenue
                provider="revenuecat"
                load={() => api.providerRevenue('revenuecat', revenueSite)}
                onConnect={(secret, liveMode) => api.connectProviderRevenue('revenuecat', revenueSite, secret, liveMode)}
                onDisconnect={() => api.disconnectProviderRevenue('revenuecat', revenueSite)}
                apiOrigin={api.apiOrigin}
              />
            {/key}
          {/if}
        {/if}
        {#if (retention || retentionFailed) && site && revenueWindow === viewWindowStart}
          <RetentionCohorts report={retention} loadFailed={retentionFailed} onRetry={() => void loadView()} />
        {/if}
        {#if (webVitals || webVitalsFailed) && site && revenueWindow === viewWindowStart}
          <WebVitals
            report={webVitals}
            loadFailed={webVitalsFailed}
            onRetry={() => void loadView()}
            onFilter={(filter) => void filterWebVitals(filter)}
          />
        {/if}
        {#if (heatmap || heatmapFailed) && site && revenueWindow === viewWindowStart}
          <Heatmap
            report={heatmap}
            loadFailed={heatmapFailed}
            onRetry={() => void loadView()}
            onFilter={(filter) => void filterHeatmap(filter)}
          />
        {/if}
      {:else if
        [
          'pages',
          'referrers',
          'countries',
          'regions',
          'cities',
          'devices',
          'browsers',
          'operating-systems',
          'campaigns'
        ].includes(view)}
        <section class="page-head">
          <div>
            <p class="eyebrow">Acquisition detail</p>
            <h2>{nav.find((item) => item.id === view)?.label}</h2>
            <p class="muted">Ranked by page views during the selected period.</p>
          </div>
          <button class="secondary button" onclick={() => void downloadCsv()}
            ><Download size={15} />Export CSV</button
          >
        </section>
        <ReportTable
          title={`${nav.find((item) => item.id === view)?.label} report`}
          rows={report}
          pageOrigin={view === 'pages' ? siteOrigin : undefined}
          linkHosts={view === 'referrers'}
          iconDimension={iconDimensions.find((dimension) => dimension === view)}
        />
      {:else if view === 'search'}
        <SearchConsoleView
          status={searchConsole}
          reports={searchReports}
          settingsHref={appHref(site.id, 'settings', range)}
          onSync={() => void syncSearchConsole()}
          syncing={loading}
        />
        {#if searchConsole?.connected && searchConsole.propertyUrl}
          {@const seo = seoReport?.sources.find((row) => row.source === 'google')}
          {#if seo?.connected}<SeoOpportunities report={seo} />{:else if seoReport === null}<p>SEO opportunities unavailable.</p>{/if}
          {#if landingsReport}<SearchLandings report={landingsReport} />{:else if landingsReport === null}<p>Landing page analysis unavailable.</p>{/if}
          {@render seoTaskPanel(site.id, 'google')}
        {/if}
      {:else if view === 'bing'}
        <BingWebmasterView
          status={bing}
          reports={bingReports}
          settingsHref={appHref(site.id, 'settings', range)}
          onSync={() => void syncBing()}
          syncing={loading}
        />
        {#if bing?.connected && bing.siteUrl}
          {@const seo = seoReport?.sources.find((row) => row.source === 'bing')}
          {#if seo?.connected}<SeoOpportunities report={seo} />{:else if seoReport === null}<p>SEO opportunities unavailable.</p>{/if}
          {@render seoTaskPanel(site.id, 'bing')}
        {/if}
      {:else if view === 'visitors'}
        <section class="panel">
          <div class="panel-head">
            <div>
              <p class="eyebrow">Audience</p>
              <h2>Recent visitors</h2>
            </div>
            <span>{visitors.length} visitors</span>
          </div>
          {#if visitors.length}
            <div class="visitor-list">
              {#each visitors as visitor (visitor.id)}
                <button onclick={() => (selectedVisitor = visitor)}
                  ><span class="country-code" title={visitor.country.slice(0, 2).toUpperCase()}
                    ><span aria-hidden="true">{flagEmoji(visitor.country)}</span></span
                  ><span
                    ><strong>{visitor.city ?? 'Unknown'}, {visitor.country}</strong><small
                      >{visitor.device} · {visitor.browser} · {visitor.page}</small
                    ></span
                  ><span>{visitor.sessions ?? 1} sessions</span></button
                >
              {/each}
            </div>
          {:else}
            <div class="empty"><Users /><p>No visitors in this period.</p></div>
          {/if}
        </section>
      {:else if view === 'goals'}
        <section class="page-head">
          <div>
            <p class="eyebrow">Outcomes</p>
            <h2>Goals</h2>
            <p class="muted">Measure the actions that matter, not just clicks.</p>
          </div>
          <button class="primary" onclick={() => (newGoal = true)}
            ><Plus size={16} />New goal</button
          >
        </section>
        <div class="goal-grid">
          {#each goals as goal}
            <article class="panel goal-card">
              <span><GoalIcon /></span>
              <div>
                <small>{goal.type}</small>
                <h3>{goal.name}</h3>
                <code>{goal.target}</code>
              </div>
              <div>
                <strong>{goal.conversions ?? 0}</strong><small>conversions</small>
              </div>
              <div>
                <strong>{formatRate(goal.conversionRate)}</strong><small>conversion rate</small>
              </div>
            </article>
          {/each}
        </div>
        {#if newGoal}
          <div class="modal-backdrop" role="presentation"
            ><form
              class="modal"
              onsubmit={(event) => {
                event.preventDefault();
                void addGoal();
              }}
              ><div class="panel-head">
                <h2>Create goal</h2>
                <button type="button" class="icon-button" onclick={() => (newGoal = false)}
                  ><X /></button
                >
              </div>
              <label
                >Goal name<input
                  bind:value={goalName}
                  required
                  placeholder="Newsletter signup"
                /></label
              ><label
                >Event name<input bind:value={goalTarget} required placeholder="signup" /></label
              >
              <div class="modal-actions">
                <button type="button" class="secondary" onclick={() => (newGoal = false)}>Cancel</button
                ><button class="primary">Create goal</button>
              </div></form
            ></div
          >
        {/if}
      {:else if view === 'settings'}
        <section class="settings-grid">
          <div class="panel settings-card">
            <p class="eyebrow">Appearance</p>
            <h2>Theme</h2>
            <p class="muted">Use your system preference or override it.</p>
            <div class="theme-options">
              {#each [{ id: 'light', label: 'Light', icon: Sun }, { id: 'dark', label: 'Dark', icon: Moon }, { id: 'system', label: 'System', icon: Smartphone }] as option}
                <button
                  class:active={theme === option.id}
                  onclick={() => updateTheme(option.id as Theme)}
                  ><option.icon /><span>{option.label}</span></button
                >
              {/each}
            </div>
          </div>
          <div class="panel settings-card">
            <p class="eyebrow">Site profile</p>
            <h2>{site.name}</h2>
            <dl>
              <div>
                <dt>Domain</dt>
                <dd>{site.domain}</dd>
              </div>
              <div>
                <dt>Write key</dt>
                <dd><code>{site.writeKey}</code></dd>
              </div>
              <div>
                <dt>Timezone</dt>
                <dd>{site.timezone ?? 'UTC'}</dd>
              </div>
            </dl>
          </div>
          <SiteIconSettingsCard {site} {apiBase} save={saveSiteIcon} />
          {#key site.id}<InternalDomainsSettingsCard {site} save={saveInternalDomains} />{/key}
          {#key site.id}<ExcludedPathsSettingsCard {site} save={saveExcludedPaths} />{/key}
          {#key site.id}<HeatmapSettingsCard {site} save={saveHeatmapPages} />{/key}
          {#key site.id}<ShareLinksSettingsCard siteId={site.id} canManage={site.canManageKeys !== false && !demo} {api} origin={page.url.origin} {apiBase} brands={brandsForSite(portfolio.groups, site.id)} />{/key}
          {#key site.id}
            {@const checkedSite = site.id}
            <TrackingHealthCard
              health={collectionHealth}
              domain={site.domain}
              check={(path) => api.installationCheck(checkedSite, path)}
            />
          {/key}
          {#if siteOrigin && ignoreVisitsLinks(siteOrigin)}
            {@const ignoreLinks = ignoreVisitsLinks(siteOrigin)!}
            <div class="panel settings-card">
              <p class="eyebrow">Your own traffic</p>
              <h2>Ignore my visits</h2>
              <p class="muted">
                Open this link once in each browser you use to keep your own visits out of reports. It saves
                a flag in that browser only. No cookies, and nothing is sent to Slimlytics.
              </p>
              <div class="test-links">
                <a class="button primary" href={ignoreLinks.ignore} target="_blank" rel="noopener">Ignore this browser</a>
                <a class="button secondary" href={ignoreLinks.resume} target="_blank" rel="noopener">Count me again</a>
              </div>
            </div>
          {/if}
          <div class="panel settings-card">
            <p class="eyebrow">Server collection</p>
            <h2>Request ingestion</h2>
            <dl>
              <div>
                <dt>Endpoint</dt>
                <dd><code>/api/ingest</code></dd>
              </div>
              <div>
                <dt>Server key</dt>
                <dd>
                  {#if site.serverWriteKey}
                    <code>{site.serverWriteKey}</code>
                  {:else}
                    <code>{site.serverWriteKeyHint ?? '…'}</code>
                    <small>Only site owners and admins can view this key.</small>
                  {/if}
                </dd>
              </div>
              <div>
                <dt>Batch limit</dt>
                <dd>100 requests</dd>
              </div>
            </dl>
            {#if site.canManageKeys !== false}
              <div class="test-links">
                <button class="secondary" onclick={() => void rotateServerKey()}>Rotate key</button>
              </div>
            {/if}
          </div>
          <div class="panel settings-card brief-settings">
            <p class="eyebrow">Delivery</p>
            <h2>Marketing briefs</h2>
            <form class="brief-form" onsubmit={createBrief}>
              <label>Name<input bind:value={briefName} maxlength="120" required /></label>
              <label>Webhook URL<input bind:value={briefWebhook} type="url" inputmode="url" placeholder="https://hooks.example.com/report" required /></label>
              <label>Frequency<select bind:value={briefFrequency}><option value="daily">Daily</option><option value="weekly">Weekly</option></select></label>
              <label class="check-field"><input type="checkbox" bind:checked={briefAnomaliesOnly} />Anomalies only</label>
              <button class="primary"><Plus />Create</button>
            </form>
            {#if newSigningSecret}
              <p class="success-message">Signing secret: <code>{newSigningSecret}</code></p>
            {/if}
            {#if reportSubscriptions.length}
              <ul class="brief-list">
                {#each reportSubscriptions as subscription}
                  <li>
                    <span><strong>{subscription.name}</strong><small>{subscription.frequency} · {subscription.lastStatus ?? 'pending'}</small></span>
                    <button class="icon-button" title="Send now" aria-label="Send now" onclick={() => void deliverBrief(subscription)}><Send /></button>
                    <button class="secondary compact" onclick={() => void toggleBrief(subscription)}>{subscription.enabled ? 'Pause' : 'Enable'}</button>
                    <button class="icon-button" title="Delete" aria-label="Delete" onclick={() => void deleteBrief(subscription)}><Trash2 /></button>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
          <div class="panel settings-card">
            <p class="eyebrow">Organic search</p>
            <h2>Google Search Console</h2>
            {#if !searchConsole?.configured}
              <p class="muted">OAuth credentials are not configured on this deployment.</p>
            {:else if !searchConsole.connected}
              <p class="muted">
                Connect your Google account to show query and page performance. Slimlytics asks for
                permission to add and verify this site in Search Console if it isn’t there yet.
              </p>
              <div class="test-links">
                <button class="primary" onclick={() => void connectSearchConsole()}>Connect</button>
              </div>
            {:else}
              <dl>
                <div><dt>Property</dt><dd>{searchConsole.propertyUrl ?? 'No match'}</dd></div>
                <div>
                  <dt>Last sync</dt>
                  <dd>{searchConsole.lastSyncedAt
                      ? new Date(searchConsole.lastSyncedAt).toLocaleString()
                      : 'Never'}</dd>
                </div>
                {#if searchConsole.lastError}
                  <div><dt>Status</dt><dd>{searchConsole.lastError}</dd></div>
                {/if}
              </dl>
              {#if !searchConsole.propertyUrl}
                {#if searchConsoleProperty}
                  <p class="muted">
                    Added <code>{searchConsoleProperty.propertyUrl}</code>. Add this DNS record at your
                    domain’s DNS provider, then verify. DNS changes can take a few minutes to appear.
                  </p>
                  {#if !searchConsoleProperty.dnsAutomation}
                    <p class="muted">Use Porkbun? <a href="/account">Connect it in your account</a> and Slimlytics adds records like this for you.</p>
                  {/if}
                  <dl aria-label="DNS verification record">
                    <div><dt>Type</dt><dd><code>{searchConsoleProperty.dnsRecord.type}</code></dd></div>
                    <div><dt>Name</dt><dd><code>{searchConsoleProperty.dnsRecord.name}</code></dd></div>
                  </dl>
                  <pre>{searchConsoleProperty.dnsRecord.value}</pre>
                {:else}
                  <p class="muted">
                    No verified property in this Google account matches {site.domain}. Slimlytics can
                    add it as a domain property and verify it with a DNS record.
                  </p>
                {/if}
              {/if}
              {#if searchConsoleNotice}<p class="muted" role="status">{searchConsoleNotice}</p>{/if}
              <div class="test-links">
                {#if !searchConsole.propertyUrl}
                  {#if searchConsoleProperty}
                    <button class="primary" disabled={searchConsoleBusy} onclick={() => void verifySearchConsoleProperty()}
                      >{searchConsoleBusy ? 'Checking…' : 'Verify'}</button
                    >
                    {#if searchConsoleProperty.dnsAutomation?.status === 'failed'}
                      <!-- Adding again is safe: Google reuses the property, Porkbun skips a record already there. -->
                      <button class="secondary" disabled={searchConsoleBusy} onclick={() => void addSearchConsoleProperty()}
                        >Retry Porkbun</button
                      >
                    {/if}
                  {:else}
                    <button class="primary" disabled={searchConsoleBusy} onclick={() => void addSearchConsoleProperty()}
                      >{searchConsoleBusy ? 'Adding…' : 'Add to Search Console'}</button
                    >
                  {/if}
                  <button class="secondary" onclick={() => void connectSearchConsole()}>Reconnect</button>
                {:else}
                  <a class="primary button" href={appHref(site.id, 'search', range)}>View data</a>
                  <button class="secondary" onclick={() => void syncSearchConsole()}>Sync now</button>
                {/if}
                <button class="secondary" disabled={searchConsoleBusy} onclick={() => void disconnectSearchConsole()}
                  >Disconnect</button
                >
              </div>
            {/if}
          </div>
          <div class="panel settings-card">
            <p class="eyebrow">Organic search</p>
            <h2>Bing Webmaster Tools</h2>
            {#if !bing?.configured}
              <p class="muted">An integration encryption key is not configured on this deployment.</p>
            {:else}
              {#if bing.connected}
                <dl>
                  <div><dt>Site</dt><dd>{bing.siteUrl ?? 'No match'}</dd></div>
                  <div>
                    <dt>Last sync</dt>
                    <dd>{bing.lastSyncedAt ? new Date(bing.lastSyncedAt).toLocaleString() : 'Never'}</dd>
                  </div>
                  {#if bing.lastError}
                    <div><dt>Status</dt><dd>{bing.lastError}</dd></div>
                  {/if}
                </dl>
              {:else if bing.oauthConfigured}
                <p class="muted">
                  Bing data also covers DuckDuckGo, Yahoo, and Ecosia. Sign in with the Microsoft account
                  you use for Bing Webmaster Tools; if {site.domain} isn’t in Bing yet, Slimlytics can add
                  and verify it for you.
                </p>
              {:else}
                <p class="muted">
                  Bing data also covers DuckDuckGo, Yahoo, and Ecosia. In
                  <a href="https://www.bing.com/webmasters" target="_blank" rel="noopener noreferrer">Bing Webmaster Tools</a>,
                  open Settings → API access, generate an API key, and paste it here. One key works for
                  every site in your Bing account, and Slimlytics can add and verify {site.domain} for you.
                </p>
              {/if}
              {#if bing.connected && !bing.siteUrl}
                {#if bingSetup}
                  <p class="muted">
                    Added <code>{bingSetup.siteUrl}</code> to Bing. Publish one of these, then verify.
                    The DNS record is usually easiest; DNS changes can take a few minutes to appear.
                  </p>
                  {#if !bingSetup.dnsAutomation}
                    <p class="muted">Use Porkbun? <a href="/account">Connect it in your account</a> and Slimlytics adds records like this for you.</p>
                  {/if}
                  <dl aria-label="Bing DNS verification record">
                    <div><dt>Type</dt><dd><code>{bingSetup.dnsRecord.type}</code></dd></div>
                    <div><dt>Name</dt><dd><code>{bingSetup.dnsRecord.name}</code></dd></div>
                    <div><dt>Full name</dt><dd><code>{bingSetup.dnsRecord.fqdn}</code></dd></div>
                    <div><dt>Value</dt><dd><code>{bingSetup.dnsRecord.value}</code></dd></div>
                  </dl>
                  <details>
                    <summary>Or use a meta tag or file</summary>
                    <p class="muted">Add this tag to the <code>&lt;head&gt;</code> of your home page:</p>
                    <pre>{bingSetup.metaTag}</pre>
                    <p class="muted">Or serve this at <code>{bingSetup.xmlFile.path}</code>:</p>
                    <pre>{bingSetup.xmlFile.content}</pre>
                  </details>
                {:else}
                  <p class="muted">Slimlytics can add {site.domain} to your Bing account and verify it for you.</p>
                {/if}
                <div class="test-links">
                  {#if bingSetup}
                    <button class="primary" disabled={bingBusy} onclick={() => void verifyBingSite()}
                      >{bingBusy ? 'Checking…' : 'Verify'}</button
                    >
                    {#if bingSetup.dnsAutomation?.status === 'failed'}
                      <button class="secondary" disabled={bingBusy} onclick={() => void addBingSite()}>Retry Porkbun</button>
                    {/if}
                  {:else}
                    <button class="primary" disabled={bingBusy} onclick={() => void addBingSite()}
                      >{bingBusy ? 'Adding…' : 'Add to Bing'}</button
                    >
                  {/if}
                </div>
              {/if}
              <!-- The key form is always offered, so a revoked or rotated key can be replaced without disconnecting. -->
              {#snippet bingKeyForm()}
                <form class="test-links" onsubmit={(event) => void connectBing(event)}>
                  <input
                    type="password"
                    autocomplete="off"
                    aria-label="Bing Webmaster API key"
                    placeholder="Bing Webmaster API key"
                    bind:value={bingApiKey}
                  />
                  <button class="primary" type="submit" disabled={bingBusy || !bingApiKey.trim()}
                    >{bingBusy ? 'Connecting…' : bing.siteUrl ? 'Replace key' : bing.connected ? 'Reconnect' : 'Connect'}</button
                  >
                </form>
              {/snippet}
              {#if bing.oauthConfigured}
                <div class="test-links">
                  <button class={bing.connected ? 'secondary' : 'primary'} disabled={bingBusy} onclick={() => void signInToBing()}
                    >{bing.connected ? 'Reconnect with Bing' : 'Connect with Bing'}</button
                  >
                </div>
                <details>
                  <summary>Use an API key instead</summary>
                  {@render bingKeyForm()}
                </details>
              {:else}
                {@render bingKeyForm()}
              {/if}
              {#if bingNotice}<p class="muted" role="status">{bingNotice}</p>{/if}
              {#if bing.connected}
                <div class="test-links">
                  {#if bing.siteUrl}
                    <a class="primary button" href={appHref(site.id, 'bing', range)}>View data</a>
                    <button class="secondary" disabled={bingBusy} onclick={() => void syncBing()}>Sync now</button>
                  {/if}
                  <button class="secondary" disabled={bingBusy} onclick={() => void disconnectBing()}>Disconnect</button>
                </div>
              {/if}
            {/if}
          </div>
          <div class="panel settings-card installation-card">
            {#key site.id}
              <AntiAdblockSettingsPanel
                {site}
                analyticsOrigin={typeof location === 'undefined'
                  ? 'https://slimlytics.com'
                  : location.origin}
                save={saveAntiAdblock}
              />
            {/key}
          </div>
        </section>
      {/if}
      {#if selectedVisitor && site}
        <VisitorDrawer visitor={selectedVisitor} {events} onClose={() => (selectedVisitor = null)} />
      {/if}
    </main>
  </div>
{/if}
