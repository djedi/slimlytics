import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SearchLandings from '../src/lib/components/SearchLandings.svelte';
import type { SearchLandingsReport } from '../src/lib/api.ts';

const evaluated = { evaluated: true };

function report(overrides: Partial<SearchLandingsReport> = {}): SearchLandingsReport {
  return {
    from: '2026-11-20',
    to: '2026-12-17',
    connected: true,
    thresholds: {
      minQueryImpressions: 100,
      minCompetitorShare: 0.1,
      weakCtrRatio: 0.5,
      maxWeakPosition: 20,
      minSessions: 30,
      minConversions: 5,
      minPageClicks: 20,
      minCorrelationDays: 14,
      limit: 25
    },
    assumptions: {
      ctrCurve: [0.28, 0.155, 0.1, 0.07, 0.05, 0.04],
      ctrCurveNote: 'Benchmark organic CTR.',
      attribution: 'Same-session goal completions after an Organic Search landing.',
      correlation: 'Co-movement, not cause.'
    },
    baselineConversionRate: 0.05,
    checks: { competingPages: evaluated, weakLandings: evaluated, valuableLandings: evaluated, correlations: evaluated },
    suppressed: { valuableLandings: 3, correlations: 1 },
    competingPages: [
      {
        query: 'blue widgets',
        impressions: 1020,
        clicks: 25,
        primaryPage: 'https://x.test/widgets',
        pages: [
          { page: 'https://x.test/widgets', clicks: 20, impressions: 600, ctr: 0.033, position: 6, share: 0.59 },
          { page: 'https://x.test/blog/blue', clicks: 5, impressions: 400, ctr: 0.0125, position: 9, share: 0.39 }
        ],
        estimate: { incrementalClicks: 15.8, assumedPosition: 6, assumedCtr: 0.04, method: 'impressions × assumed CTR − current clicks' }
      }
    ],
    weakLandings: [
      {
        query: 'pricing plans',
        page: 'https://x.test/about',
        clicks: 2,
        impressions: 400,
        ctr: 0.005,
        position: 5,
        expectedCtr: 0.05,
        queryTermsInPath: false,
        reasons: ['ctrBelowExpected', 'queryTermsNotInPath'],
        estimate: { incrementalClicks: 18, assumedPosition: 5, assumedCtr: 0.05, method: 'impressions × (benchmark − current CTR)' }
      }
    ],
    valuableLandings: [
      {
        path: '/buy',
        attribution: 'sameSessionGoalCompletion',
        organicSessions: 100,
        convertingSessions: 12,
        conversionRate: 0.12,
        lift: 1.4,
        searchClicks: 45,
        searchImpressions: 1200,
        topQueries: [{ query: 'buy widgets', clicks: 40, impressions: 900 }]
      }
    ],
    correlations: [
      { page: 'https://x.test/buy', kind: 'aggregateCorrelation', days: 28, searchClicks: 112, siteConversions: 224, coefficient: 0.82 }
    ],
    ...overrides
  };
}

describe('Search landings', () => {
  afterEach(cleanup);

  it('shows competing pages, weak matches and estimates with their assumptions', () => {
    render(SearchLandings, { report: report() });
    const body = document.body;
    const competing = screen.getByText('blue widgets').closest('tr')!;
    expect(competing).toHaveTextContent('/widgets');
    expect(competing).toHaveTextContent('/blog/blue');
    expect(competing).toHaveTextContent('+16 clicks');
    const weak = screen.getByText('pricing plans').closest('tr')!;
    expect(weak).toHaveTextContent('/about');
    expect(weak).toHaveTextContent('+18 clicks');
    expect(weak).toHaveTextContent(/query terms not in URL/i);
    expect(body).toHaveTextContent('Benchmark organic CTR.');
    expect(body).toHaveTextContent('impressions × assumed CTR − current clicks');
  });

  it('keeps attributed conversions apart from correlations and counts suppressed pages', () => {
    render(SearchLandings, { report: report() });
    const attributed = screen.getByRole('table', { name: 'Attributed organic landings' });
    expect(attributed).toHaveTextContent('/buy');
    expect(attributed).toHaveTextContent('12 of 100');
    expect(attributed).toHaveTextContent('12.0%');
    expect(attributed).toHaveTextContent('+140%');
    expect(attributed).not.toHaveTextContent('0.82');
    const correlated = screen.getByRole('table', { name: 'Aggregate correlations' });
    expect(correlated).toHaveTextContent('0.82');
    expect(document.body).toHaveTextContent(/not cause/i);
    expect(document.body).toHaveTextContent('3 landing pages hidden');
  });

  it('explains per-page correlation floors when no sample qualifies', () => {
    render(SearchLandings, { report: report({ correlations: [] }) });
    expect(document.body).toHaveTextContent('14 reported page days');
    expect(document.body).toHaveTextContent('5 site goals');
  });

  it('explains checks that were not evaluated instead of reporting nothing found', () => {
    const off = { evaluated: false, reason: 'notConnected' as const };
    render(SearchLandings, {
      report: report({
        connected: false,
        checks: {
          competingPages: off,
          weakLandings: off,
          valuableLandings: { evaluated: false, reason: 'noOrganicLandings' },
          correlations: { evaluated: false, reason: 'insufficientDays' }
        },
        competingPages: [],
        weakLandings: [],
        valuableLandings: [],
        correlations: [],
        suppressed: { valuableLandings: 0, correlations: 0 }
      })
    });
    expect(document.body).toHaveTextContent(/Connect Google Search Console/);
    expect(document.body).toHaveTextContent(/No Organic Search landings/);
    expect(document.body).toHaveTextContent(/at least 14 synced days/);
    expect(document.body).not.toHaveTextContent('No competing pages');
  });
});
