/**
 * Browser-only robots.txt interpreter for AI crawlers, following RFC 9309:
 * - a crawler obeys the group whose User-agent matches its product token (case-insensitive),
 *   falling back to `*`; repeated groups for the same token are merged;
 * - within the group the longest matching rule wins, and Allow wins a tie;
 * - `*` matches any sequence and a trailing `$` anchors the end of the path.
 * The rules are only a request. Nothing here can show whether a vendor actually obeys them.
 */

export const MAX_ROBOTS_BYTES = 500 * 1024; // RFC 9309 §2.5: parse at least 500 KiB.

export type Purpose = 'training' | 'search' | 'user';
export interface AiAgent {
  token: string;
  vendor: string;
  purpose: Purpose;
  note: string;
  source: string;
}

const OPENAI = 'https://platform.openai.com/docs/bots';
const ANTHROPIC = 'https://support.anthropic.com/en/articles/8896518-does-anthropic-crawl-data-from-the-web-and-how-can-site-owners-block-the-crawler';
const PERPLEXITY = 'https://docs.perplexity.ai/guides/bots';

export const AI_AGENTS: readonly AiAgent[] = [
  { token: 'GPTBot', vendor: 'OpenAI', purpose: 'training', note: 'Collects content that may be used to train OpenAI models.', source: OPENAI },
  { token: 'OAI-SearchBot', vendor: 'OpenAI', purpose: 'search', note: 'Finds pages for search results in ChatGPT.', source: OPENAI },
  { token: 'ChatGPT-User', vendor: 'OpenAI', purpose: 'user', note: 'Fetches a page when a person asks ChatGPT to. OpenAI says robots.txt rules may not apply.', source: OPENAI },
  { token: 'ClaudeBot', vendor: 'Anthropic', purpose: 'training', note: 'Collects content that may be used to train Claude models.', source: ANTHROPIC },
  { token: 'Claude-SearchBot', vendor: 'Anthropic', purpose: 'search', note: 'Finds pages for search results in Claude.', source: ANTHROPIC },
  { token: 'Claude-User', vendor: 'Anthropic', purpose: 'user', note: 'Fetches a page when a person asks Claude to.', source: ANTHROPIC },
  { token: 'Google-Extended', vendor: 'Google', purpose: 'training', note: 'A control token, not a separate crawler. Googlebot does the fetching; this rule controls use for Gemini training and grounding. It does not affect Google Search.', source: 'https://developers.google.com/search/docs/crawling-indexing/google-common-crawlers' },
  { token: 'Applebot-Extended', vendor: 'Apple', purpose: 'training', note: 'A control token. Applebot fetches; this rule controls use for Apple model training.', source: 'https://support.apple.com/en-us/119829' },
  { token: 'PerplexityBot', vendor: 'Perplexity', purpose: 'search', note: 'Finds pages for Perplexity search results.', source: PERPLEXITY },
  { token: 'Perplexity-User', vendor: 'Perplexity', purpose: 'user', note: 'Fetches a page when a person asks Perplexity to. Perplexity says it generally ignores robots.txt.', source: PERPLEXITY },
  { token: 'CCBot', vendor: 'Common Crawl', purpose: 'training', note: 'Builds the public Common Crawl dataset, which many AI models use.', source: 'https://commoncrawl.org/ccbot' },
  { token: 'meta-externalagent', vendor: 'Meta', purpose: 'training', note: 'Collects content for Meta AI training and products.', source: 'https://developers.facebook.com/docs/sharing/webmasters/web-crawlers/' }
];

export interface Rule { allow: boolean; pattern: string; line: number }
export interface Group { agents: string[]; rules: Rule[]; lines: number[] }
export interface Issue { line: number; message: string }
export interface ParsedRobots { groups: Group[]; issues: Issue[]; ambiguous: boolean }

const KNOWN = new Set(['user-agent', 'allow', 'disallow', 'sitemap', 'crawl-delay', 'host', 'clean-param', 'request-rate', 'visit-time', 'noindex', 'content-signal']);

export function parseRobots(text: string): ParsedRobots {
  const groups: Group[] = [];
  const issues: Issue[] = [];
  let current: Group | null = null;
  let collectingAgents = false;
  let ambiguous = false;
  const lines = text.replace(/^﻿/, '').split(/\r\n|\r|\n/);
  lines.forEach((raw, index) => {
    const line = index + 1;
    const content = raw.split('#', 1)[0].trim();
    if (!content) return;
    if (/^<(!doctype|html|head|body)/i.test(content)) {
      ambiguous = true;
      issues.push({ line, message: 'This looks like HTML, not robots.txt. Paste the plain text file.' });
      return;
    }
    const colon = content.indexOf(':');
    if (colon < 0) {
      if (current && /^(disallow|allow)\b/i.test(content)) current.lines.push(line);
      else ambiguous = true;
      issues.push({ line, message: 'Ignored: missing ":" between the directive and its value.' });
      return;
    }
    const key = content.slice(0, colon).trim().toLowerCase();
    const value = content.slice(colon + 1).trim();
    if (key === 'user-agent') {
      if (!current || !collectingAgents) {
        current = { agents: [], rules: [], lines: [] };
        groups.push(current);
      }
      collectingAgents = true;
      current.lines.push(line);
      if (!/^(?:\*|[a-z_-]+)$/i.test(value)) {
        ambiguous = true;
        issues.push({ line, message: 'Expected a single User-agent token or *.' });
      }
      else current.agents.push(value.toLowerCase());
      return;
    }
    if (key === 'allow' || key === 'disallow') {
      collectingAgents = false;
      if (!current) {
        ambiguous = true;
        issues.push({ line, message: `Ignored: ${key === 'allow' ? 'Allow' : 'Disallow'} appears before any User-agent line.` });
        return;
      }
      current.lines.push(line);
      if (!value) return; // An empty rule matches nothing.
      if (!value.startsWith('/')) {
        issues.push({ line, message: `Path "${value}" should start with "/". Crawlers may read it differently.` });

        return;
      }
      current.rules.push({ allow: key === 'allow', pattern: value, line });
      return;
    }
    if (!KNOWN.has(key)) {
      if (!current || key.startsWith('user')) ambiguous = true;
      const original = content.slice(0, colon).trim();
      issues.push({ line, message: `Unknown directive "${original}" was ignored. Check the spelling.` });
      if (current) current.lines.push(line);
    }
  });
  return { groups: groups.filter(g => g.agents.length), issues, ambiguous };
}

/** Uppercase percent-escapes and percent-encode non-ASCII so patterns and paths compare equally. */
function canonical(value: string): string {
  let out = '';
  for (const ch of value.replace(/[\uD800-\uDFFF]/gu, '�')) out += /[^!-~]/.test(ch) ? encodeURIComponent(ch) : ch;
  return out.replace(/%[0-9a-f]{2}/gi, m => {
    const ch = String.fromCharCode(parseInt(m.slice(1), 16));
    return /[a-z0-9._~-]/i.test(ch) ? ch : m.toUpperCase();
  });
}

/** Match literal segments in order, reserving the suffix for an end anchor. */
function matches(pattern: string, path: string): boolean {
  const anchored = pattern.endsWith('$');
  const parts = (anchored ? pattern.slice(0, -1) : pattern).split('*');
  if (!path.startsWith(parts[0])) return false;
  if (parts.length === 1) return !anchored || path === parts[0];
  const suffix = anchored ? parts.pop()! : '';
  let offset = parts[0].length;
  for (let i = 1; i < parts.length; i++) {
    const start = path.indexOf(parts[i], offset);
    if (start < 0) return false;
    offset = start + parts[i].length;
  }
  return offset + suffix.length <= path.length && path.endsWith(suffix);
}

export interface Evaluation { allowed: boolean; rule: Rule | null; group: string | null; groupLines: number[]; implicit?: boolean }

export function evaluate(parsed: ParsedRobots, token: string, path: string): Evaluation {
  const wanted = token.toLowerCase();
  let selected = parsed.groups.filter(g => g.agents.includes(wanted));
  let group: string | null = token;
  if (!selected.length) {
    selected = parsed.groups.filter(g => g.agents.includes('*'));
    group = selected.length ? '*' : null;
  }
  let best: Rule | null = null;
  let bestLen = -1;
  const target = canonical(path);
  if (target === '/robots.txt') {
    return { allowed: true, rule: null, group, groupLines: [], implicit: true };
  }
  for (const rule of selected.flatMap(g => g.rules)) {
    const pattern = canonical(rule.pattern).replace(/\*+/g, '*');
    if (!matches(pattern, target)) continue;
    // Strip only for scoring: removing a star can expose a literal $ as an anchor.
    const specificity = pattern.replace(/\*\$?$/, '').length;
    if (specificity > bestLen || (specificity === bestLen && rule.allow && !best?.allow)) {
      best = rule;
      bestLen = specificity;
    }
  }
  return { allowed: best ? best.allow : true, rule: best, group, groupLines: selected.flatMap(g => g.lines) };
}

export function normalizePath(input: string): { path?: string; error?: string } {
  const value = input.trim();
  if (value.length > 8192) return { error: 'Enter a path or URL of at most 8192 characters.' };
  if (!value) return { path: '/' };
  let url: URL;
  try {
    if (/^https?:\/\//i.test(value)) url = new URL(value);
    else if (/^[a-z][a-z0-9+.-]*:/i.test(value)) return { error: 'Enter a path such as /blog or a full http(s) address.' };
    // Append to a fixed origin so // remains path data, not a new authority.
    else url = new URL('https://example.invalid' + (value.startsWith('/') ? value : '/' + value));
  } catch {
    return { error: 'That is not a valid path or address.' };
  }
  return { path: url.pathname + url.search };
}

export type Status = 'allowed' | 'blocked' | 'uncertain';
export interface Verdict { agent: AiAgent; status: Status; group: string | null; rule: Rule | null; reason: string }
export interface CheckResult { results: Verdict[]; issues: Issue[]; error?: string }

export function checkAiCrawlers(robots: string, path: string): CheckResult {
  if (new TextEncoder().encode(robots).length > MAX_ROBOTS_BYTES) {
    return { results: [], issues: [], error: `That file is too large. Crawlers may stop reading after ${MAX_ROBOTS_BYTES / 1024} KiB.` };
  }
  const parsed = parseRobots(robots);
  const results = AI_AGENTS.map((agent): Verdict => {
    const ev = evaluate(parsed, agent.token, path);
    const where = ev.group === null
      ? 'No group names this agent and there is no "User-agent: *" group'
      : ev.group === '*' ? 'The "User-agent: *" group applies' : `The "User-agent: ${agent.token}" group applies`;
    const why = ev.rule
      ? `"${ev.rule.allow ? 'Allow' : 'Disallow'}: ${ev.rule.pattern}" (line ${ev.rule.line}) is the most specific match`
      : 'no rule matches this path';
    const ruled = ev.allowed ? 'allows' : 'restricts';
    let status: Status = ev.allowed ? 'allowed' : 'blocked';
    let reason = ev.implicit
      ? 'Fetching /robots.txt is implicitly allowed by RFC 9309 §2.2.2, regardless of the listed rules.'
      : `${where}; ${why}, so the file ${ruled} this path.`;
    const lines = new Set(ev.groupLines);
    const dirty = parsed.issues.find(i => lines.has(i.line));
    if (parsed.ambiguous && !ev.implicit) {
      status = 'uncertain';
      reason = 'The file contains malformed or ungrouped records. Check the reported lines before relying on this interpretation. ' + reason;
    } else if (dirty) {
      status = 'uncertain';
      reason += ` There is a problem on line ${dirty.line}, so crawlers may read this group differently.`;
    } else if (agent.token === 'ChatGPT-User' || agent.token === 'Perplexity-User') {
      status = 'uncertain';
      reason += ` The file says ${ev.allowed ? 'allowed' : 'blocked'}, but this agent acts for a person and the vendor says robots.txt may not apply.`;
    }
    return { agent, status, group: ev.group, rule: ev.rule, reason };
  });
  return { results, issues: parsed.issues };
}
