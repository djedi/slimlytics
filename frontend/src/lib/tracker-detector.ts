// Browser-local tracker detector. Mirrors backend/src/tracker_detector.rs and uses the same
// signatures (a test keeps tracker-signatures.json identical to the backend copy), so pasted
// HTML is analysed without leaving the browser.
import signatures from './tracker-signatures.json';

export type VendorCategory = 'analytics' | 'tagManager' | 'productAnalytics' | 'sessionReplay' | 'advertising';
export type Severity = 'pass' | 'info' | 'warn' | 'fail';

export interface Signature { id: string; name: string; category: VendorCategory; cookieless: boolean; patterns: string[]; loaders: string[] }
export interface DetectedVendor { id: string; name: string; category: VendorCategory; cookieless: boolean; evidence: string; loaderCount: number }
export interface Finding { id: string; severity: Severity; summary: string; remedy?: string }
export interface Cta { headline: string; label: string; href: string }
export interface DetectorReport {
  source: 'browser' | 'server';
  requestedUrl?: string;
  finalUrl?: string;
  vendors: DetectedVendor[];
  findings: Finding[];
  limits: string[];
  cta: Cta;
}

export const trackerSignatures = signatures as Signature[];

export const categoryLabels: Record<VendorCategory, string> = {
  analytics: 'Analytics',
  tagManager: 'Tag manager',
  productAnalytics: 'Product analytics',
  sessionReplay: 'Session replay',
  advertising: 'Advertising'
};

/** Largest pasted page analysed, matching the server's 1 MiB cap. */
export const MAX_PASTE_CHARS = 1024 * 1024;

function normalize(html: string): string {
  // A detached template is inert: never mount its contents or load their resources.
  const template = document.createElement('template');
  template.innerHTML = html;
  const parts: string[] = [];
  for (const script of template.content.querySelectorAll('script')) {
    const type = script.getAttribute('type')?.trim().toLowerCase() || '';
    if (type !== 'module' && (script.hasAttribute('nomodule') || !['', 'text/javascript', 'application/javascript', 'text/ecmascript', 'application/ecmascript'].includes(type))) continue;
    const src = script.getAttribute('src');
    if (src === null) parts.push(script.textContent || '');
    else if (src.trim()) {
      parts.push(src);
      for (const key of ['data-write-key', 'data-website-id']) {
        if (script.getAttribute(key)?.trim()) parts.push(`${key}=`);
      }
    }
  }
  return parts.join('\n').replace(/[A-Z]+/g, (match) => match.toLowerCase());
}

function occurrences(text: string, needle: string): number {
  let count = 0;
  for (let at = text.indexOf(needle); at >= 0; at = text.indexOf(needle, at + needle.length)) count++;
  return count;
}

export function detectVendors(html: string): DetectedVendor[] {
  const text = normalize(html);
  const found: DetectedVendor[] = [];
  for (const signature of trackerSignatures) {
    const evidence = signature.patterns.find((pattern) => text.includes(pattern));
    if (!evidence) continue;
    const counts = signature.loaders.map((loader) => occurrences(text, loader));
    // Slimlytics auto-configuration and explicit init can describe one install.
    const loaderCount = signature.id === 'slimlytics'
      ? Math.max(0, ...counts)
      : counts.reduce((total, count) => total + count, 0);
    found.push({ id: signature.id, name: signature.name, category: signature.category, cookieless: signature.cookieless, evidence, loaderCount });
  }
  return found;
}

export function detectorLimits(source: DetectorReport['source']): string[] {
  return [
    'Only the HTML as served is inspected; tags injected later by a tag manager, consent tool or JavaScript are not visible.',
    'Detection uses known script URLs and snippets, so self-hosted or renamed trackers can be missed.',
    'This is a static check: it cannot confirm that events actually reach a vendor. Use the browser Network panel for that.',
    source === 'server'
      ? 'The server fetches one public HTTPS page (no query string), follows at most 3 redirects on the same site, reads at most 1 MiB and stores nothing from it.'
      : 'Pasted HTML is analysed in your browser and never uploaded.'
  ];
}

export function buildReport(source: DetectorReport['source'], vendors: DetectedVendor[]): DetectorReport {
  const findings: Finding[] = [];
  const hasSlimlytics = vendors.some((vendor) => vendor.id === 'slimlytics');
  const analytics = vendors.filter((vendor) => vendor.category === 'analytics').map((vendor) => vendor.name);
  if (vendors.length === 0) {
    findings.push({ id: 'noTracker', severity: 'warn', summary: 'No known analytics or tracking tags were found in this page.', remedy: 'If you expected one, it may be injected by a tag manager or only on other pages. Otherwise, add an analytics snippet to every page.' });
  }
  if (hasSlimlytics) {
    findings.push({ id: 'slimlytics', severity: 'pass', summary: 'A Slimlytics tracker is installed.', remedy: 'Sign in and run Settings → Collection → Installation check to verify the write key, proxy, CSP and ingestion.' });
  }
  if (analytics.length > 1) {
    findings.push({ id: 'multipleAnalytics', severity: 'warn', summary: `${analytics.length} analytics tools run on this page: ${analytics.join(', ')}.`, remedy: 'Running several analytics tools slows the page and makes numbers disagree. Keep one source of truth.' });
  }
  for (const vendor of vendors.filter((vendor) => vendor.loaderCount > 1)) {
    findings.push({ id: 'duplicateTag', severity: 'warn', summary: `${vendor.name} appears to be loaded ${vendor.loaderCount} times.`, remedy: 'Duplicate loaders usually double-count page views. Remove all but one.' });
  }
  if (vendors.some((vendor) => vendor.id === 'universalAnalytics')) {
    findings.push({ id: 'retiredVendor', severity: 'fail', summary: 'Universal Analytics stopped processing data in 2023; this tag collects nothing.', remedy: 'Remove the analytics.js/ga.js snippet.' });
  }
  if (vendors.some((vendor) => vendor.id === 'gtm')) {
    findings.push({ id: 'tagManager', severity: 'info', summary: 'Google Tag Manager is present; tags it loads at runtime are not visible to this check.', remedy: 'Use GTM Preview mode or the browser Network panel to see which tags fire.' });
  }
  const cookieVendors = vendors.filter((vendor) => !vendor.cookieless).map((vendor) => vendor.name);
  if (cookieVendors.length) {
    findings.push({ id: 'consent', severity: 'info', summary: `These tools typically set cookies or device identifiers: ${cookieVendors.join(', ')}.`, remedy: 'In many jurisdictions they need prior consent. Cookieless analytics avoids the banner for measurement.' });
  }
  if (!findings.length) {
    findings.push({ id: 'detected', severity: 'info', summary: 'A known tracker signature was found.', remedy: 'Verify page views in the browser Network panel.' });
  }
  const cta: Cta = hasSlimlytics
    ? { headline: 'Verify the full installation', label: 'Open the installation check', href: '/app' }
    : vendors.length === 0
      ? { headline: 'Add cookieless analytics in a minute', label: 'Create a free site', href: '/register' }
      : { headline: 'Measure without cookies or consent banners', label: 'Try Slimlytics alongside your current tools', href: '/register' };
  return { source, vendors, findings, limits: detectorLimits(source), cta };
}

/** Mirrors the server's URL rules so obviously unsafe input never leaves the browser. */
export function normalizeCheckUrl(input: string): string | null {
  const trimmed = input.trim();
  if (!trimmed || trimmed.length > 2048) return null;
  let url: URL;
  try {
    url = new URL(trimmed.includes('://') ? trimmed : `https://${trimmed}`);
  } catch {
    return null;
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
  if (url.port || url.username || url.password) return null;
  const host = url.hostname;
  if (!host.includes('.') || host.startsWith('[') || /^\d+(\.\d+){3}$/.test(host) || host === 'localhost' || host.endsWith('.localhost')) return null;
  url.protocol = 'https:';
  url.search = '';
  url.hash = '';
  return url.toString();
}
