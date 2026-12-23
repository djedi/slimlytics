/**
 * Browser-only campaign URL builder. Filter common private keys, including the tracker's
 * sensitive query parameters. Arbitrary paths and campaign labels still need human review.
 */
export interface UtmInput {
  url: string;
  source: string;
  medium: string;
  campaign: string;
  term?: string;
  content?: string;
}

export type UtmField = keyof UtmInput;
export interface UtmError { field: UtmField; message: string }
export interface UtmResult {
  /** The campaign URL, or '' when any error blocks it. */
  url: string;
  errors: UtmError[];
  warnings: string[];
  /** Names of sensitive parameters removed from the destination. */
  removed: string[];
}

export const UTM_FIELDS = ['source', 'medium', 'campaign', 'term', 'content'] as const;
export const REQUIRED_FIELDS: readonly UtmField[] = ['source', 'medium', 'campaign'];
export const MAX_VALUE = 200;
export const MAX_URL = 2048;
const SENSITIVE = /^(?:(?:access|refresh|id)?[-_]?token|auth|authorization|password|passwd|(?:client_)?secret|api[-_]?key|email|phone|session(?:_?id)?|code|signature)$/i;

export const emptyInput = (): UtmInput => ({ url: '', source: '', medium: '', campaign: '', term: '', content: '' });

function parseDestination(raw: string): { url?: URL; error?: string } {
  const value = raw.trim();
  if (!value) return { error: 'Enter the page the link should open.' };
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(value)?.[1]?.toLowerCase();
  if (scheme && scheme !== 'http' && scheme !== 'https' && !/^[^/]+:\d+/.test(value)) {
    return { error: 'Use an http or https web address.' };
  }
  let url: URL;
  try {
    url = new URL(scheme === 'http' || scheme === 'https' ? value : `https://${value}`);
  } catch {
    return { error: 'That is not a valid web address.' };
  }
  if (!/^https?:$/.test(url.protocol) || !url.hostname.includes('.') && url.hostname !== 'localhost') {
    return { error: 'Enter a full address such as example.com/landing.' };
  }
  if (url.username || url.password) return { error: 'Remove the username or password from the address.' };
  if (url.hash.includes('=')) return { error: 'Remove fragment parameters, which can contain private login details.' };
  return { url };
}

export function buildCampaignUrl(input: UtmInput): UtmResult {
  const errors: UtmError[] = [];
  const warnings: string[] = [];
  const removed: string[] = [];
  const parsed = parseDestination(input.url);
  if (parsed.error) errors.push({ field: 'url', message: parsed.error });

  const values: Record<string, string> = {};
  for (const field of UTM_FIELDS) {
    const value = (input[field] ?? '').trim();
    if (!value && REQUIRED_FIELDS.includes(field)) errors.push({ field, message: `Campaign ${field} is required.` });
    else if (value.length > MAX_VALUE) errors.push({ field, message: `Keep campaign ${field} under ${MAX_VALUE} characters.` });
    values[field] = value;
  }
  if (errors.length || !parsed.url) return { url: '', errors, warnings, removed };

  const url = parsed.url;
  const kept = new URLSearchParams();
  const replaced = new Set<string>();
  for (const [key, value] of url.searchParams) {
    if (SENSITIVE.test(key)) removed.push(key);
    else if (/^utm_/i.test(key)) replaced.add(key.toLowerCase());
    else kept.append(key, value);
  }
  for (const field of UTM_FIELDS) if (values[field]) kept.append(`utm_${field}`, values[field]);
  url.search = kept.toString();

  if (removed.length) warnings.push(`Removed private parameters from the destination: ${removed.join(', ')}.`);
  if (replaced.size) warnings.push(`Replaced existing ${[...replaced].join(', ')} with your values.`);
  if (UTM_FIELDS.some(field => values[field] !== values[field].toLowerCase())) {
    warnings.push('Reports treat "Email" and "email" as different sources; lowercase keeps them together.');
  }
  if (url.protocol === 'http:') warnings.push('This address uses http; use https if the site supports it.');
  const href = url.href;
  if (href.length > MAX_URL) warnings.push(`The URL is ${href.length} characters; some apps cut links over ${MAX_URL}.`);
  return { url: href, errors, warnings, removed };
}
