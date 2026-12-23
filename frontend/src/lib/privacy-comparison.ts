/**
 * Privacy analytics comparison shown at /tools/privacy-analytics-comparison.
 *
 * Every cell links the public page it is based on. Vendors change their products, so update
 * `checkedOn` whenever cells are re-checked; the page warns readers once the data is older than
 * STALE_AFTER_DAYS. Only list facts a reader can confirm at the linked source: no prices, traffic
 * limits or performance claims, which go stale fastest.
 */
export type Verdict = 'yes' | 'no' | 'partial';
export interface Cell { verdict: Verdict; note: string; source: string }
export interface Criterion { id: 'cookieless' | 'openSource' | 'selfHost'; label: string; definition: string }
export interface Product { name: string; values: Record<Criterion['id'], Cell> }

export const STALE_AFTER_DAYS = 180;

const repo = 'https://github.com/djedi/slimlytics';

export const comparison: { checkedOn: string; criteria: Criterion[]; products: Product[] } = {
  checkedOn: '2026-12-22',
  criteria: [
    {
      id: 'cookieless',
      label: 'Cookieless by default',
      definition: 'Yes only if the standard install sets no cookies without extra configuration. "Partial" means a cookieless mode exists but is off by default.'
    },
    {
      id: 'openSource',
      label: 'Open-source license',
      definition: 'Yes only if the analytics server source is published under an OSI-approved license. Publishing just the tracking script does not count.'
    },
    {
      id: 'selfHost',
      label: 'Officially self-hostable',
      definition: 'Yes only if the vendor documents running the product on your own infrastructure.'
    }
  ],
  products: [
    {
      name: 'Slimlytics',
      values: {
        cookieless: { verdict: 'yes', note: 'Cookieless, site-scoped visitor IDs.', source: `${repo}/blob/main/docs/PRIVACY.md` },
        openSource: { verdict: 'yes', note: 'AGPL-3.0 only.', source: `${repo}/blob/main/LICENSE` },
        selfHost: { verdict: 'yes', note: 'Docker Compose deployment.', source: `${repo}#readme` }
      }
    },
    {
      name: 'Plausible CE',
      values: {
        cookieless: { verdict: 'yes', note: 'No cookies or persistent identifiers.', source: 'https://github.com/plausible/analytics' },
        openSource: { verdict: 'yes', note: 'AGPL-3.0 or later.', source: 'https://github.com/plausible/analytics' },
        selfHost: { verdict: 'yes', note: 'Community Edition.', source: 'https://github.com/plausible/community-edition' }
      }
    },
    {
      name: 'Matomo On-Premise',
      values: {
        cookieless: { verdict: 'partial', note: 'Sets cookies unless tracking cookies are disabled.', source: 'https://github.com/matomo-org/matomo/blob/HEAD/js/piwik.js' },
        openSource: { verdict: 'yes', note: 'GPL-3.0 or later.', source: 'https://github.com/matomo-org/matomo' },
        selfHost: { verdict: 'yes', note: 'PHP and MySQL on your server.', source: 'https://github.com/matomo-org/matomo' }
      }
    }
  ]
};

export const verdictLabels: Record<Verdict, string> = { yes: 'Yes', no: 'No', partial: 'Partial' };

/** Whole days since the comparison was checked. */
export function comparisonAgeDays(now = new Date()): number {
  return Math.floor((now.getTime() - Date.parse(`${comparison.checkedOn}T00:00:00Z`)) / 864e5);
}
