/**
 * GA4 → Slimlytics migration helpers. Everything runs in the browser: pasted event lists and
 * CSV exports are never uploaded. Reports carry column names, counts and event names only, never
 * cell values, so identifiers and private URL parameters in an export are not echoed back.
 */

export type MappingStatus = 'automatic' | 'opt-in' | 'custom' | 'derived' | 'unsupported';

export interface GoalSuggestion { name: string; eventName: string; pathPattern?: string }

export interface EventMapping {
  ga4: string;
  status: MappingStatus;
  /** The Slimlytics event name, when one exists. */
  slimlytics?: string;
  /** `data-auto-events` key that enables an opt-in event. */
  autoEvent?: string;
  code?: string;
  goal?: GoalSuggestion;
  note: string;
}

/** Matches the collector and goal limits (see backend/src/goals.rs). */
export const MAX_EVENT_NAME = 120;
export const MAX_EVENT_NAMES = 200;
export const MAX_EXPORT_BYTES = 5 * 1024 * 1024;

const quote = (value: string) => `'${value.replace(/\\/g, '\\\\').replace(/'/g, "\\'")}'`;
const eventCode = (name: string, props?: string) => `Slimlytics.event(${quote(name)}${props ? `, ${props}` : ''});`;

type Known = Omit<EventMapping, 'ga4' | 'goal'> & { goal?: boolean };
const optIn = (slimlytics: string, autoEvent: string, note: string): Known => ({ status: 'opt-in', slimlytics, autoEvent, note, goal: true });
const derived = (note: string): Known => ({ status: 'derived', note });

const KNOWN: Record<string, Known> = {
  page_view: { status: 'automatic', slimlytics: 'pageview', note: 'Recorded automatically, including SPA navigation. Document titles are not stored.' },
  screen_view: { status: 'unsupported', note: 'App screen views are not collected; Slimlytics tracks websites.' },
  session_start: derived('Sessions are computed from pageviews; no event is needed.'),
  first_visit: derived('New visitors are estimated from rotating, cookieless identifiers; no event is needed.'),
  user_engagement: derived('Slimlytics does not measure foreground engagement time. Use scroll depth or attention reports instead.'),
  click: optIn('outbound', 'outbound', 'Outbound link clicks. Enable with data-auto-events="outbound".'),
  file_download: optIn('download', 'downloads', 'Enable with data-auto-events="downloads". The file extension is recorded.'),
  form_submit: optIn('form_submit', 'forms', 'Enable with data-auto-events="forms". Form values are never captured.'),
  form_start: { status: 'unsupported', note: 'Form interaction before submit is not tracked, to avoid capturing typing. Use form_submit.' },
  scroll: optIn('scroll_depth', 'scroll', 'GA4 records 90% only; Slimlytics records 25/50/75/100% by default.'),
  video_start: optIn('video', 'video', 'Self-hosted <video> elements only; the action property is "play".'),
  video_progress: optIn('video', 'video', 'Recorded at 25/50/75% with an action property.'),
  video_complete: optIn('video', 'video', 'Recorded with an action property of "complete".'),
  view_search_results: { status: 'automatic', slimlytics: 'pageview', note: 'Search pages appear as pageviews. Query text is not extracted into a separate report.' },
  purchase: { status: 'custom', slimlytics: 'purchase', code: eventCode('purchase', "{ revenue: 49.0, currency: 'USD' }"), goal: true, note: 'Send numeric revenue and a three-letter currency. Do not send order IDs that identify a person.' },
  refund: { status: 'custom', slimlytics: 'refund', code: eventCode('refund', "{ revenue: -49.0, currency: 'USD' }"), note: 'Server-confirmed refunds are more reliable; see revenue attribution docs.' }
};

const CONTROL = /[\u0000-\u001f\u007f]/;

function nameProblem(name: string): string | undefined {
  if (name.length > MAX_EVENT_NAME) return `Longer than ${MAX_EVENT_NAME} characters.`;
  if (CONTROL.test(name)) return 'Contains control characters.';
  if (!/^\p{L}[\p{L}\p{N}_]*$/u.test(name)) return 'Start with a letter and use only letters, digits and underscores.';
  return undefined;
}

export function mapEvent(name: string): EventMapping {
  const known = Object.hasOwn(KNOWN, name) ? KNOWN[name] : undefined;
  if (known) {
    const { goal, ...rest } = known;
    return { ga4: name, ...rest, ...(goal && rest.slimlytics ? { goal: { name, eventName: rest.slimlytics } } : {}) };
  }
  return {
    ga4: name,
    status: 'custom',
    slimlytics: name,
    code: eventCode(name),
    goal: { name, eventName: name },
    note: 'Call this where your site sends the GA4 event. Keep properties free of personal data.'
  };
}

export interface MapEventsResult { mappings: EventMapping[]; invalid: Array<{ name: string; reason: string }>; truncated: boolean }

export function mapEvents(text: string): MapEventsResult {
  const seen = new Set<string>();
  const mappings: EventMapping[] = [];
  const invalid: MapEventsResult['invalid'] = [];
  let truncated = false;
  for (const raw of text.split(/[\n,]/)) {
    const name = raw.trim();
    if (!name || seen.has(name)) continue;
    if (seen.size >= MAX_EVENT_NAMES) { truncated = true; break; }
    seen.add(name);
    const reason = nameProblem(name);
    if (reason) invalid.push({ name: name.replace(/[\u0000-\u001f\u007f]/g, '?').slice(0, 40), reason });

    else mappings.push(mapEvent(name));
  }
  return { mappings, invalid, truncated };
}

export interface UtmMapping { parameter: string; supported: boolean; report?: string; note: string }

const UTM: Record<string, string> = {
  utm_source: 'Source tag collected separately from the referring URL.',
  utm_medium: 'Medium tag collected; not a separate Campaigns grouping.',
  utm_campaign: 'Campaign name in the Campaigns report.',
  utm_term: 'Term tag collected; not a separate Campaigns grouping.',
  utm_content: 'Content tag collected; not a separate Campaigns grouping.'
};

export const UTM_PARAMETERS = [...Object.keys(UTM), 'utm_id', 'utm_source_platform', 'utm_creative_format', 'utm_marketing_tactic', 'gclid'];

export function mapUtmParameter(parameter: string): UtmMapping {
  const key = parameter.trim().toLowerCase();
  if (Object.hasOwn(UTM, key)) return { parameter: key, supported: true, report: 'Campaigns', note: UTM[key] };
  if (/^(gclid|dclid|gbraid|wbraid|fbclid|msclkid)$/.test(key)) {
    return { parameter: key, supported: false, note: 'Ad-click IDs are not joined to ad accounts. Add utm_source/utm_medium to paid links instead.' };
  }
  return { parameter: key, supported: false, note: 'Not reported. Put what you need into utm_campaign or utm_content.' };
}

export interface MetricDifference { metric: string; slimlytics: string; expected: string }

export const METRIC_DIFFERENCES: MetricDifference[] = [
  { metric: 'Users', slimlytics: 'Visitors', expected: 'Often higher over long ranges. Cookieless identifiers rotate, so a returning person may be counted again in a later period or on another device.' },
  { metric: 'Sessions', slimlytics: 'Sessions', expected: 'Compare inactivity windows and identifier rotation. A campaign change alone does not restart a GA4 session.' },
  { metric: 'Views', slimlytics: 'Pageviews', expected: 'Often higher. GA4 needs consent in many regions and is blocked more often; Slimlytics is cookieless and can use a first-party proxy.' },
  { metric: 'Engagement rate', slimlytics: 'Bounce rate', expected: 'Not comparable. GA4 counts key-event, 10-second or 2-pageview sessions as engaged; Slimlytics reports single-page sessions as bounces.' },
  { metric: 'Conversions', slimlytics: 'Goals', expected: 'Goals count matching events. GA4 key events use attribution models and may be modelled for consented-out users; Slimlytics does not model.' },
  { metric: 'Traffic sources', slimlytics: 'Referrers and Campaigns', expected: 'GA4 attributes direct visits to earlier campaigns; Slimlytics reports the referrer or UTM of each visit as seen.' },
  { metric: 'Country/city', slimlytics: 'Countries', expected: 'Similar at country level. Slimlytics does not store raw IP addresses.' }
];

export const DUAL_RUN_CHECKS = [
  'Install Slimlytics next to GA4 on every page template (do not remove GA4 yet).',
  'Enable the opt-in automatic events that replace your GA4 enhanced measurement.',
  'Add Slimlytics.event() calls next to each custom GA4 event you keep.',
  'Create goals for your GA4 key events.',
  'Run both for at least 14 days, including a full weekend.',
  'Compare pageviews per page and campaign totals; expect the differences listed below.',
  'Check the realtime view and a test conversion from a private window.',
  'Export GA4 history before removing the GA4 tag.'
];

/* ---------------------------------------------------------------- CSV export validation */

interface CsvRecord { line: number; fields: string[]; error?: string }

function parseRecords(text: string): { records: CsvRecord[]; comments: number } {
  const records: CsvRecord[] = [];
  let cells = 0;
  let comments = 0;
  let line = 1;
  let i = 0;
  const n = text.length;
  while (i < n) {
    const start = line;
    // Skip blank and GA4 "#" comment lines between records.
    if (text[i] === '\n' || (text[i] === '\r' && text[i + 1] === '\n')) {
      i += text[i] === '\r' ? 2 : 1;
      line++;
      continue;
    }
    if (text[i] === '#') {
      comments++;
      while (i < n && text[i] !== '\n') i++;
      continue;
    }
    const fields: string[] = [];
    let field = '';
    let error: string | undefined;
    let done = false;
    while (!done) {
      if (text[i] === '"') {
        i++;
        let closed = false;
        while (i < n) {
          if (text[i] === '"') {
            if (text[i + 1] === '"') { field += '"'; i += 2; continue; }
            i++;
            closed = true;
            break;
          }
          if (text[i] === '\n') line++;
          field += text[i++];
        }
        if (closed && i < n && !/[,\r\n]/.test(text[i])) error = 'Unexpected text after quote.';
        if (!closed) error = 'A quoted value is never closed.';
      }
      while (i < n && text[i] !== ',' && text[i] !== '\n' && text[i] !== '\r') {
        if (text[i] === '"') error = 'Unexpected quote.';
        field += text[i++];
      }
      if (++cells > 250000 || fields.length >= 256 || records.length > 50000) {
        return { records: [], comments: -1 };
      }
      fields.push(field);
      field = '';
      if (text[i] === ',') { i++; continue; }
      if (text[i] === '\r') { i++; if (text[i] !== '\n') line++; }
      if (text[i] === '\n') { i++; line++; }
      done = true;
    }
    records.push({ line: start, fields, error });
  }
  return { records, comments };
}

export function parseCsv(text: string): { rows: string[][]; comments: number; firstLine: number } {
  const { records, comments } = parseRecords(text);
  return { rows: records.map(r => r.fields), comments, firstLine: records[0]?.line ?? 0 };
}

export type ColumnStatus = 'mapped' | 'unsupported' | 'identifier';
export interface ColumnReport { name: string; status: ColumnStatus; target?: string; note: string; nonEmpty: number }
export interface EventSummary { name: string; rows: number; count: number; mapping: EventMapping }
export interface ExportReport {
  errors: string[];
  rowCount: number;
  rejected: Array<{ line: number; message: string }>;
  columns: ColumnReport[];
  events: EventSummary[];
  /** URL cells whose query string has private parameters (token, email, …). */
  redactedValues: number;
  /** Event names Slimlytics cannot accept (too long or control characters). */
  invalidEventNames: number;
  comments: number;
  omittedEvents: number;
}

const norm = (name: string) => name.toLowerCase().replace(/[^a-z0-9]/g, '');

const URL_COLUMNS = {
  pagepath: 'Pages', pagepathandscreenclass: 'Pages', landingpage: 'Pages (entry)',
  landingpagequerystring: 'Pages (entry)',
  pagepathquerystringandscreenclass: 'Pages', fullpageurl: 'Pages',
  pagepathquerystring: 'Pages', pagelocation: 'Pages', pagereferrer: 'Referrers', fullpagereferrer: 'Referrers',
};

const MAPPED: Record<string, string> = {
  ...URL_COLUMNS,
  eventname: 'Event name',
  sessionsource: 'Campaign source', firstusersource: 'Campaign source', source: 'Campaign source',
  sessionmedium: 'Campaign medium', firstusermedium: 'Campaign medium', medium: 'Campaign medium',
  sessioncampaign: 'Campaign name', sessioncampaignname: 'Campaign name', campaign: 'Campaign name', campaignname: 'Campaign name',
  sessionmanualterm: 'Campaign term', manualterm: 'Campaign term', sessionmanualadcontent: 'Campaign content', manualadcontent: 'Campaign content',
  sessionsourcemedium: 'Campaign source / medium', country: 'Countries', devicecategory: 'Devices', browser: 'Devices (browser)',
  operatingsystem: 'Devices (OS)', date: 'Date', eventdate: 'Date', eventtimestamp: 'Date', eventcount: 'Event count',
  views: 'Pageviews', screenpageviews: 'Pageviews', sessions: 'Sessions', totalusers: 'Visitors', activeusers: 'Visitors',
  users: 'Visitors', newusers: 'Visitors (estimate)', keyevents: 'Goal completions', conversions: 'Goal completions',
  purchaserevenue: 'Revenue', totalrevenue: 'Revenue', eventvalue: 'Revenue property'
};

const IDENTIFIER = /^(userid|userpseudoid|clientid|gasessionid|sessionid|transactionid|email|emailaddress|ip|ipaddress|phone|streamid|deviceid|advertisingid)$/;

const SENSITIVE_PARAM = /^(?:(?:access|refresh|id)?[-_]?token|auth|authorization|password|passwd|(?:client_)?secret|api[-_]?key|email|phone|session(?:_?id)?|code|signature)$/i;

function hasPrivateQuery(value: string): boolean {
  const [path] = value.split('#', 1);
  const start = path.indexOf('?');
  if (start < 0) return false;
  for (const key of new URLSearchParams(path.slice(start)).keys()) {
    if (SENSITIVE_PARAM.test(key)) return true;
  }
  return false;
}

function classify(name: string): Omit<ColumnReport, 'nonEmpty'> {
  const key = norm(name);
  if (IDENTIFIER.test(key)) {
    return { name, status: 'identifier', note: 'Personal or device identifier. Slimlytics never imports or stores it; values are ignored.' };
  }
  const target = Object.hasOwn(MAPPED, key) ? MAPPED[key] : undefined;
  if (target) return { name, status: 'mapped', target, note: `Comparable to ${target}.` };
  return { name, status: 'unsupported', note: 'No Slimlytics equivalent. Keep the GA4 export if you need this field.' };
}

export function validateExport(text: string): ExportReport {
  const report: ExportReport = { errors: [], rowCount: 0, rejected: [], columns: [], events: [], redactedValues: 0, invalidEventNames: 0, comments: 0, omittedEvents: 0 };
  if (text.length > MAX_EXPORT_BYTES || new TextEncoder().encode(text).length > MAX_EXPORT_BYTES) {
    report.errors.push(`The export is too large; split it into files under ${MAX_EXPORT_BYTES / 1024 / 1024} MB.`);
    return report;
  }
  if (!text.trim()) {
    report.errors.push('The export is empty.');
    return report;
  }
  if (/[\u0000-\u0008\u000e-\u001f]/.test(text)) {
    report.errors.push('This is not a text CSV file. In GA4 choose Share → Download file → Download CSV.');
    return report;
  }
  const { records, comments } = parseRecords(text.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n'));
  if (comments < 0) {
    report.errors.push('Split the CSV: maximum 50,000 rows, 256 columns and 250,000 cells including headers.');
    return report;
  }
  report.comments = comments;
  const [header, ...rows] = records;
  if (!header || header.error) {
    report.errors.push('The header row could not be read.');
    return report;
  }
  const names = header.fields.map(f => f.trim());
  report.columns = names.map(name => ({ ...classify(name), nonEmpty: 0 }));
  if (!report.columns.some(c => c.status === 'mapped')) {
    report.errors.push('No GA4 columns found. Export a report or exploration that includes dimensions such as Event name or Page path.');
    return report;
  }
  if (!rows.length) {
    report.errors.push('The export has a header but no data rows.');
    return report;
  }
  const keys = names.map(norm);
  if (names.some(name => !name) || ['eventname', 'eventcount'].some(k => keys.filter(key => key === k).length > 1)) {
    report.errors.push('Check for empty headers or duplicate Event name / Event count columns.');
    return report;
  }
  const eventIdx = keys.indexOf('eventname');
  const countIdx = keys.indexOf('eventcount');
  const events = new Map<string, { rows: number; count: number }>();
  for (const row of rows) {
    if (row.error) { report.rejected.push({ line: row.line, message: row.error }); continue; }
    if (row.fields.length !== names.length) {
      report.rejected.push({ line: row.line, message: `Expected ${names.length} values but found ${row.fields.length}.` });
      continue;
    }
    const rawCount = countIdx < 0 ? '1' : row.fields[countIdx].trim();
    const parsed = Number(rawCount.replace(/,/g, ''));
    if (!/^(?:\d+|\d{1,3}(?:,\d{3})+)$/.test(rawCount) || !Number.isSafeInteger(parsed)) {
      report.rejected.push({ line: row.line, message: 'Expected a non-negative integer Event count.' });
      continue;
    }
    const eventName = row.fields[eventIdx]?.trim();
    if (eventIdx >= 0 && (!eventName || !Number.isSafeInteger((events.get(eventName)?.count ?? 0) + parsed))) {
      report.rejected.push({ line: row.line, message: 'Missing event name or event total too large.' });
      continue;
    }
    report.rowCount++;
    row.fields.forEach((value, idx) => {
      if (!value.trim()) return;
      report.columns[idx].nonEmpty++;
      // Unsupported and custom dimensions can contain URLs too.
      if (value.includes('?') && hasPrivateQuery(value)) report.redactedValues++;
    });
    if (eventIdx >= 0) {
      const name = row.fields[eventIdx].trim();
      if (!name) continue;

      const entry = events.get(name) ?? { rows: 0, count: 0 };
      entry.rows++;
      entry.count += parsed;
      events.set(name, entry);
    }
  }
  const all = [...events];
  report.invalidEventNames = all.filter(([name]) => nameProblem(name)).length;
  report.omittedEvents = Math.max(0, all.length - report.invalidEventNames - MAX_EVENT_NAMES);
  report.events = all
    .filter(([name]) => !nameProblem(name))
    .map(([name, v]) => ({ name, ...v, mapping: mapEvent(name) }))
    .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
    .slice(0, MAX_EVENT_NAMES);
  return report;
}
