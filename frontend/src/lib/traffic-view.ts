/** Which traffic the dashboard counts. `human` is the default and matches the API default. */
export type TrafficView = 'human' | 'suspected' | 'all';

export const TRAFFIC_VIEW_STORAGE_KEY = 'slimlytics_traffic';

export const TRAFFIC_VIEWS: { value: TrafficView; label: string; short: string }[] = [
  { value: 'human', label: 'People', short: 'People' },
  { value: 'suspected', label: 'People + suspected bots', short: '+ Suspected' },
  { value: 'all', label: 'All traffic', short: 'All' }
];

/** What a non-default view adds, for the banner that keeps inflated numbers from passing as people. */
export const TRAFFIC_VIEW_NOTICE: Record<Exclude<TrafficView, 'human'>, string> = {
  suspected: 'Showing people plus traffic that bot detection flagged as automated. These numbers are higher than your real visitors.',
  all: 'Showing all traffic, including search engine and AI crawlers and other bots. These numbers are not visitors.'
};

export const BOT_REASON_LABELS: Record<string, string> = {
  rapid: 'crawl-speed browsing',
  'unparseable-ua': 'unrecognisable browser',
  webdriver: 'automated browser',
  datacenter: 'cloud or hosting network'
};

export function isTrafficView(value: unknown): value is TrafficView {
  return value === 'human' || value === 'suspected' || value === 'all';
}

/** The saved choice, or People when nothing (or something unknown) is stored. */
export function loadTrafficView(storage: Pick<Storage, 'getItem'> | undefined = globalThis.localStorage): TrafficView {
  try {
    const saved = storage?.getItem(TRAFFIC_VIEW_STORAGE_KEY);
    return isTrafficView(saved) ? saved : 'human';
  } catch {
    return 'human';
  }
}

export function saveTrafficView(view: TrafficView, storage: Pick<Storage, 'setItem' | 'removeItem'> | undefined = globalThis.localStorage) {
  try {
    // People is the default: storing nothing keeps it the default for anyone who never switches.
    if (view === 'human') storage?.removeItem(TRAFFIC_VIEW_STORAGE_KEY);
    else storage?.setItem(TRAFFIC_VIEW_STORAGE_KEY, view);
  } catch {
    /* storage blocked: the choice lasts for this page only */
  }
}

/** Query-string suffix for report requests; empty for People so default URLs are unchanged. */
export function trafficQuery(view: TrafficView): string {
  return view === 'human' ? '' : `&traffic=${view}`;
}
