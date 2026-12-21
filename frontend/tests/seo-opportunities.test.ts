import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import SeoOpportunities from '../src/lib/components/SeoOpportunities.svelte';
import type { SeoSourceReport } from '../src/lib/api.ts';

const thresholds = {
  minImpressions: 100,
  minPreviousClicks: 20,
  minPreviousImpressions: 50,
  minCoverage: 0.8,
  minPosition: 4,
  maxPosition: 15,
  risingGrowth: 0.5,
  decayDrop: 0.3,
  limit: 25
};
const coverage = (current: number, previous: number) => ({
  current: { from: '2026-11-20', to: '2026-12-17', days: 28, coveredDays: current, ratio: current / 28 },
  previous: { from: '2026-10-23', to: '2026-11-19', days: 28, coveredDays: previous, ratio: previous / 28 }
});
const evaluated = { evaluated: true };

function report(overrides: Partial<SeoSourceReport> = {}): SeoSourceReport {
  return {
    source: 'google',
    connected: true,
    comparable: true,
    coverage: coverage(28, 28),
    thresholds,
    checks: { quickWins: evaluated, risingQueries: evaluated, decayingPages: evaluated, inactivePages: evaluated },
    quickWins: [
      { query: 'striking distance', clicks: 2, impressions: 900, ctr: 2 / 900, position: 7.2, expectedCtr: 0.029, ctrGap: 0.027, potentialClicks: 24, evidence: { coveredDays: 28, rankedImpressions: 900 } }
    ],
    risingQueries: [
      { query: 'brand new', impressions: 300, previousImpressions: null, impressionsPerDay: 10.7, previousImpressionsPerDay: null, growth: null, previouslyReported: false, clicks: 5, previousClicks: null, position: 13.4, previousPosition: null, increasePerDay: null }
    ],
    decayingPages: [
      { page: 'https://x.test/decay', clicks: 112, previousClicks: 280, clicksPerDay: 4, previousClicksPerDay: 10, change: -0.6, firstHalfClicksPerDay: 4, secondHalfClicksPerDay: 4, impressions: 3000, previousImpressions: 4000, position: 7, previousPosition: 5, lostClicksPerDay: 6 }
    ],
    inactivePages: [
      { page: 'https://x.test/gone', impressions: null, clicks: null, previousImpressions: 600, previousClicks: 30, previousPosition: 8, lastSeen: '2026-11-19' }
    ],
    ...overrides
  };
}

describe('SEO opportunities', () => {
  afterEach(cleanup);

  it('shows findings with their evidence, coverage and matched periods', () => {
    render(SeoOpportunities, { report: report() });
    const body = document.body;
    expect(body).toHaveTextContent('striking distance');
    expect(body).toHaveTextContent('+24 clicks');
    expect(body).toHaveTextContent('28 of 28 days');
    expect(body).toHaveTextContent('Nov 20 – Dec 17');
    expect(body).toHaveTextContent('Oct 23 – Nov 19');
    expect(body).toHaveTextContent('/decay');
    expect(body).toHaveTextContent('−60%');
    expect(body).toHaveTextContent('/gone');
    expect(body).toHaveTextContent('at least 100 impressions');
  });

  it('labels rows missing from the previous period as not reported, never zero', () => {
    render(SeoOpportunities, { report: report() });
    const row = screen.getByText('brand new').closest('tr')!;
    expect(row).toHaveTextContent('Not reported');
    expect(row).not.toHaveTextContent(/\b0\b/);
    const gone = screen.getByText('/gone').closest('tr')!;
    expect(gone).toHaveTextContent('None reported');
  });

  it('explains withheld comparisons instead of showing empty lists as nothing found', () => {
    const unevaluated = { evaluated: false, reason: 'insufficientCoverage' as const };
    render(SeoOpportunities, {
      report: report({
        comparable: false,
        coverage: coverage(28, 5),
        checks: { quickWins: evaluated, risingQueries: unevaluated, decayingPages: unevaluated, inactivePages: unevaluated },
        risingQueries: [],
        decayingPages: [],
        inactivePages: []
      })
    });
    expect(document.body).toHaveTextContent('5 of 28 days');
    expect(document.body).toHaveTextContent(/needs at least 80% of days synced in both periods/i);
    expect(document.body).not.toHaveTextContent('No rising queries');
  });

  it('says when an engine is not connected', () => {
    const off = { evaluated: false, reason: 'notConnected' as const };
    render(SeoOpportunities, {
      report: report({
        source: 'bing',
        connected: false,
        comparable: false,
        coverage: coverage(0, 0),
        checks: { quickWins: off, risingQueries: off, decayingPages: off, inactivePages: off },
        quickWins: [],
        risingQueries: [],
        decayingPages: [],
        inactivePages: []
      })
    });
    expect(document.body).toHaveTextContent(/Connect Bing Webmaster Tools/);
  });
});
