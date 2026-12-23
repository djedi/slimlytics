// Shareable milestone images (SVG/PNG) and printable PDF reports, built entirely in the
// browser from stats the owner already sees. Nothing is uploaded or published: the owner
// previews, then downloads or prints. See docs/MILESTONE_REPORTS.md.
//
// Privacy: the model only ever copies the fields listed below. Site IDs, write/server/proxy
// keys and the domain never reach the output unless the owner opts into showing the domain.

import type { Overview, Site } from './api.ts';
import { allowedMetrics, safeAccent, safeLogo, type PortfolioBrand } from './branding.ts';
import { TRAFFIC_VIEWS, type TrafficView } from './traffic-view.ts';
import { duration, formatRate } from './ui.ts';

export type ReportPeriod = { from: string; to: string; traffic: TrafficView };

export type MilestoneStat = 'visitors' | 'pageViews' | 'sessions' | 'bounceRate' | 'avgDuration';

export const MILESTONE_STATS: { key: MilestoneStat; label: string }[] = [
  { key: 'visitors', label: 'Visitors' },
  { key: 'pageViews', label: 'Page views' },
  { key: 'sessions', label: 'Sessions' },
  { key: 'bounceRate', label: 'Bounce rate' },
  { key: 'avgDuration', label: 'Visit duration' }
];

/** Below this many visitors, rates and changes are noisy; the report says so. */
export const SMALL_SAMPLE_VISITORS = 100;
const TITLE_MAX = 80;
const BRANDING_MAX = 40;
const BRAND_NAME_MAX = 60;
const BRAND_FOOTER_MAX = 160;

export interface MilestoneOptions {
  stats: MilestoneStat[];
  title?: string;
  showSiteName: boolean;
  showDomain: boolean;
  branding?: string;
  attribution: boolean;
  link?: string;
  /** Client branding (#161) with the sites it may be used for; replaces `branding`. */
  brand?: PortfolioBrand & { siteIds: string[] };
}

export interface MilestoneReport {
  title: string;
  siteLabel: string;
  from: string;
  to: string;
  stats: { key: MilestoneStat; label: string; value: string }[];
  caveats: string[];
  branding: string | null;
  attribution: string | null;
  link: string | null;
  footer: string | null;
  accent: string | null;
  /** A validated PNG/JPEG `data:` URL. */
  logo: string | null;
}

export function truncate(text: string, max: number): string {
  const clean = text.replace(/\s+/g, ' ').replace(/[\p{Cc}\p{Cs}\uFFFE\uFFFF]/gu, '').trim();
  const chars = Array.from(clean);
  return chars.length <= max ? clean : `${chars.slice(0, max - 1).join('').trimEnd()}…`;
}

/** Greedy word wrap to at most `lines` lines; overlong words are hard-split, overflow gets an ellipsis. */
export function wrapText(text: string, width: number, lines: number): string[] {
  const words = text.split(/\s+/).filter(Boolean).flatMap((w) => w.match(new RegExp(`.{1,${width}}`, 'gu')) ?? []);
  const out: string[] = [];
  let line = '';
  let i = 0;
  for (; i < words.length; i++) {
    const next = line ? `${line} ${words[i]}` : words[i];
    if (Array.from(next).length <= width) { line = next; continue; }
    out.push(line);
    line = words[i];
    if (out.length === lines) break;
  }
  if (out.length < lines && line) { out.push(line); line = ''; i = words.length; }
  if (i < words.length && out.length) out[out.length - 1] = truncate(`${out[out.length - 1]} ${words[i]}`, width);
  return out.slice(0, lines);
}

/** Only http(s), without credentials, query or fragment (which commonly carry tokens). */
export function safeReportLink(raw: string | undefined): string | null {
  if (!raw?.trim()) return null;
  let url: URL;
  try { url = new URL(raw.trim()); } catch { return null; }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
  url.username = '';
  url.password = '';
  url.search = '';
  url.hash = '';
  return url.href.length <= 80 ? url.href : null;
}

function statValue(key: MilestoneStat, o: Overview): string {
  switch (key) {
    case 'visitors': return o.visitors.toLocaleString('en-US');
    case 'pageViews': return o.pageViews.toLocaleString('en-US');
    case 'sessions': return o.sessions.toLocaleString('en-US');
    case 'bounceRate': return formatRate(o.bounceRate);
    case 'avgDuration': return duration(o.avgDuration);
  }
}

export function buildMilestoneReport(
  site: Pick<Site, 'name' | 'domain'> & { id?: string },
  overview: Overview,
  options: MilestoneOptions,
  period?: ReportPeriod
): MilestoneReport {
  const { brand } = options;
  if (brand && !(site.id && brand.siteIds.includes(site.id))) {
    throw new Error('That client’s portfolio does not include this site.');
  }
  const allowed: string[] | null = brand ? allowedMetrics(brand.template) : null;
  const chosen = MILESTONE_STATS.filter((s) => options.stats.includes(s.key) && (!allowed || allowed.includes(s.key)));
  if (!chosen.length) throw new Error('Choose at least one stat to include.');
  const label = [options.showSiteName ? site.name : '', options.showDomain ? site.domain : '']
    .filter(Boolean)
    .join(' · ');
  const dates = period ? [period.from, period.to] : overview.trend.map((p) => p.date).sort();
  const traffic = period?.traffic ?? 'human';
  const trafficLabel = TRAFFIC_VIEWS.find(view => view.value === traffic)!.label;
  const caveats = [`Traffic: ${trafficLabel}${traffic === 'all' ? ' (includes bots)' : ''}. Cookieless counts are estimates.`];
  if (overview.visitors < SMALL_SAMPLE_VISITORS) {
    caveats.unshift(`Small sample: fewer than ${SMALL_SAMPLE_VISITORS} visitors, so rates can swing widely.`);
  }
  const branding = brand
    ? truncate(brand.displayName, BRAND_NAME_MAX)
    : options.branding?.trim() ? truncate(options.branding, BRANDING_MAX) : null;
  return {
    title: truncate(options.title?.trim() || 'Milestone report', TITLE_MAX),
    siteLabel: truncate(label || 'A website', TITLE_MAX),
    from: dates[0] ?? '',
    to: dates[dates.length - 1] ?? '',
    stats: chosen.map((s) => ({ ...s, value: statValue(s.key, overview) })),
    caveats,
    branding,
    attribution: options.attribution && (!brand || brand.attribution) ? 'Made with Slimlytics' : null,
    link: safeReportLink(options.link),
    footer: brand?.footer.trim() ? truncate(brand.footer, BRAND_FOOTER_MAX) : null,
    accent: safeAccent(brand?.accentColor),
    logo: safeLogo(brand?.logo)
  };
}

const esc = (s: string) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');

export function dateRangeText(r: Pick<MilestoneReport, 'from' | 'to'>): string {
  return r.from && r.to ? `${r.from} – ${r.to}` : 'Date range unavailable';
}

/** A plain-language summary used as the image's accessible description. */
export function reportSummary(r: MilestoneReport): string {
  return [
    `${r.title} for ${r.siteLabel}, ${dateRangeText(r)}.`,
    ...r.stats.map((s) => `${s.label}: ${s.value}.`),
    ...r.caveats, r.branding, ...(r.footer ? [r.footer] : []), r.attribution, r.link
  ].join(' ');
}

export const IMAGE_WIDTH = 1200;
export const IMAGE_HEIGHT = 630;

/** A 1200×630 social-card SVG. High-contrast colors (≥ 7:1 for text on the background). */
export function renderMilestoneSvg(r: MilestoneReport): string {
  const W = IMAGE_WIDTH, H = IMAGE_HEIGHT;
  // Reserve space for wide glyphs without stretching short labels.
  const fit = (text: string, size: number, width: number) =>
    Array.from(text).length * size * 1.15 > width ? ` textLength="${width}" lengthAdjust="spacingAndGlyphs"` : '';
  const titleLines = wrapText(r.title, 34, 2);
  const titleText = titleLines
    .map((line, i) => `<tspan x="64" dy="${i ? 60 : 0}"${fit(line, 52, 1072)}>${esc(line)}</tspan>`)
    .join('');
  const statsY = 140 + titleLines.length * 60 + 40;
  const colW = (W - 128) / r.stats.length;
  const stats = r.stats
    .map((s, i) => {
      const x = 64 + i * colW;
      const size = r.stats.length > 3 ? 54 : 72;
      const constrained = s.value.length * size * 0.72 > colW - 16;
      return `<g><text x="${x}" y="${statsY}" font-size="${size}"${constrained ? fit(s.value, size, colW - 16) : ''} font-weight="700" fill="#ffffff">${esc(s.value)}</text>` +
        `<text x="${x}" y="${statsY + 40}" font-size="26" fill="#d6dbe4">${esc(s.label)}</text></g>`;
    })
    .join('');
  // The printable page has room for the whole footer; the card keeps a readable part of it.
  const footer = [r.branding, r.footer && truncate(r.footer, 50), r.attribution].filter(Boolean).join(' · ');
  // The accent only colors the edge bar, so any client color keeps the text readable.
  const accent = r.accent ?? '#4fd1c5';
  const textAccent = r.accent ? '#d6dbe4' : '#4fd1c5';
  const footerWidth = r.logo ? 850 : 1072;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="mr-title mr-desc" font-family="system-ui, -apple-system, Segoe UI, sans-serif">` +
    `<title id="mr-title">${esc(`${r.title} — ${r.siteLabel}`)}</title>` +
    `<desc id="mr-desc">${esc(reportSummary(r))}</desc>` +
    `<rect width="${W}" height="${H}" fill="#14213d"/>` +
    `<rect x="0" y="0" width="12" height="${H}" fill="${accent}"/>` +
    `<text x="64" y="60" font-size="26" fill="#d6dbe4"${fit(r.siteLabel, 26, 714)}>${esc(r.siteLabel)}</text>` +
    `<text x="1136" y="60" text-anchor="end" font-size="23" fill="${textAccent}">${esc(dateRangeText(r))}</text>` +
    `<text x="64" y="150" font-size="52" font-weight="700" fill="#ffffff">${titleText}</text>` +
    stats +
    r.caveats.map((text, i) => `<text x="64" y="${438 + i * 32}" font-size="20" fill="#d6dbe4">${esc(text)}</text>`).join('') +
    (footer ? `<text x="64" y="544" font-size="22" fill="#ffffff"${fit(footer, 22, footerWidth)}>${esc(footer)}</text>` : '') +
    (r.link ? `<text x="64" y="582" font-size="22" fill="${textAccent}"${fit(r.link, 22, footerWidth)}>${esc(r.link)}</text>` : '') +
    // A white plate keeps dark or transparent logos visible on the dark card.
    (r.logo
      ? `<rect x="936" y="506" width="200" height="92" rx="10" fill="#ffffff"/>` +
        `<image x="948" y="516" width="176" height="72" preserveAspectRatio="xMidYMid meet" href="${esc(r.logo)}"/>`
      : '') +
    `</svg>`
  );
}

/** A self-contained printable document; the browser's "Save as PDF" turns it into a PDF. */
export function renderPrintableHtml(r: MilestoneReport): string {
  const rows = r.stats.map((s) => `<tr><th scope="row">${esc(s.label)}</th><td>${esc(s.value)}</td></tr>`).join('');
  const link = r.link ? `<p><a href="${esc(r.link)}">${esc(r.link)}</a></p>` : '';
  const logo = r.logo ? `<img class="logo" src="${esc(r.logo)}" alt="${esc(r.branding ?? '')}">\n` : '';
  const foot = [r.branding, r.footer, r.attribution].filter(Boolean).map((t) => esc(t!)).join(' · ');
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${esc(r.title)}</title>
<style>
@page { size: A4; margin: 18mm; }
body { font: 14px/1.5 system-ui, sans-serif; color: #111; margin: 0; overflow-wrap: anywhere; }
h1 { font-size: 26px; margin: 0 0 4px; overflow-wrap: anywhere; }
.meta { color: #444; margin: 0 0 16px; overflow-wrap: anywhere; }
table { border-collapse: collapse; width: 100%; margin: 16px 0; }
th, td { border-bottom: 1px solid #ccc; padding: 8px; text-align: left; }
td { font-weight: 700; font-variant-numeric: tabular-nums; }
.caveats { color: #333; font-size: 12px; }
svg { max-width: 100%; height: auto; }
.logo { display: block; max-width: 200px; max-height: 64px; margin: 0 0 12px; }
${r.accent ? `h1 { border-bottom: 4px solid ${r.accent}; padding-bottom: 8px; }\n` : ''}</style></head><body>
${logo}<h1>${esc(r.title)}</h1>
<p class="meta">${esc(r.siteLabel)} · ${esc(dateRangeText(r))}</p>
${renderMilestoneSvg(r)}
<table><caption class="meta">Selected stats</caption><tbody>${rows}</tbody></table>
<ul class="caveats">${r.caveats.map((c) => `<li>${esc(c)}</li>`).join('')}</ul>
${link}${foot ? `<p class="meta">${foot}</p>` : ''}
</body></html>`;
}

export function reportFilename(r: MilestoneReport, ext: string): string {
  const slug = r.title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40) || 'report';
  return `${slug}-${r.to || 'undated'}.${ext}`;
}
