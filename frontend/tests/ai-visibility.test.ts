import { cleanup, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import AiVisibility from '../src/lib/components/insights/AiVisibility.svelte';
import type { AiPlatformVisibility, AiSourceTotals, AiVisibilityReport } from '../src/lib/api.ts';

const totals = (overrides: Partial<AiSourceTotals> = {}): AiSourceTotals => ({
  sessions: 0,
  priorSessions: 0,
  growth: null,
  pageViews: 0,
  conversions: 0,
  conversionRate: null,
  revenue: 0,
  taggedWithoutReferrer: 0,
  ...overrides
});

const platform = (name: string, overrides: Partial<AiPlatformVisibility> = {}): AiPlatformVisibility => ({
  platform: name,
  referrals: totals(),
  crawls: { search: 0, training: 0, agent: 0, total: 0, prior: 0, attributable: name !== 'Other AI' },
  referralsPerThousandCrawls: null,
  frequentCrawlsFewReferrals: false,
  topPages: [],
  crawledPages: [],
  ...overrides
});

function report(overrides: Partial<AiVisibilityReport> = {}): AiVisibilityReport {
  return {
    from: '2026-12-01',
    to: '2026-12-21',
    platforms: [
      platform('ChatGPT', {
        referrals: totals({ sessions: 2, priorSessions: 1, growth: 1, pageViews: 4, conversions: 1, conversionRate: 0.5, revenue: 99, taggedWithoutReferrer: 1 }),
        crawls: { search: 2, training: 3, agent: 1, total: 6, prior: 0, attributable: true },
        referralsPerThousandCrawls: 333.3,
        topPages: [{ path: '/pricing', sessions: 1, conversions: 1, revenue: 99 }]
      }),
      platform('Claude', {
        crawls: { search: 0, training: 120, agent: 2, total: 122, prior: 0, attributable: true },
        referralsPerThousandCrawls: 0,
        frequentCrawlsFewReferrals: true,
        crawledPages: [{ path: '/docs/setup', crawls: 120 }]
      }),
      platform('Perplexity'),
      platform('Gemini'),
      platform('Copilot', { crawls: { search: 0, training: 0, agent: 0, total: 0, prior: 0, attributable: false } }),
      platform('Grok'),
      platform('Other AI', { referrals: totals({ sessions: 1 }) })
    ],
    search: [{ ...totals({ sessions: 2, priorSessions: 1, growth: 1, conversions: 1, conversionRate: 0.5, revenue: 10 }), name: 'Google', topPages: [{ path: '/organic', sessions: 2, conversions: 1, revenue: 10 }] }],
    searchCrawls: { Google: 7 },
    sources: [
      { ...totals({ sessions: 4, conversions: 1, conversionRate: 0.25, revenue: 99 }), kind: 'ai', topPages: [] },
      { ...totals({ sessions: 3, conversions: 1, conversionRate: 0.3333, revenue: 10 }), kind: 'search', topPages: [] },
      { ...totals({ sessions: 2 }), kind: 'direct', topPages: [] },
      { ...totals(), kind: 'other', topPages: [] }
    ],
    revenueCurrencies: ['USD'],
    hasUnknownCurrency: false,
    unknowns: {
      unattributedAiCrawls: [{ name: 'CCBot', crawls: 4 }],
      otherAiReferralSessions: 1,
      directSessions: 2,
      directDeepLinkSessions: 1,
      otherReferralSessions: 0
    },
    thresholds: { minCrawls: 50, crawlsPerReferral: 50 },
    limits: ['Citations are inferred, not observed.'],
    ...overrides
  };
}

describe('AI visibility', () => {
  afterEach(cleanup);

  it('does not label unknown amounts as USD', () => {
    render(AiVisibility, { report: report({ hasUnknownCurrency: true }) });
    expect(document.body).not.toHaveTextContent('$99');
    expect(document.body).toHaveTextContent(/unknown currency/i);
  });

  it('separates human referrals from search, training and agent crawls per assistant', () => {
    render(AiVisibility, { report: report() });
    const table = screen.getByRole('table', { name: 'AI assistants: referrals and crawls' });
    for (const name of ['ChatGPT', 'Claude', 'Perplexity', 'Gemini', 'Copilot', 'Grok']) {
      expect(within(table).getByText(name)).toBeInTheDocument();
    }
    const gpt = within(table).getByText('ChatGPT').closest('tr')!;
    expect(gpt).toHaveTextContent('2 sessions');
    expect(gpt).toHaveTextContent('+100%');
    expect(gpt).toHaveTextContent('$99');
    expect(gpt.querySelector('[data-crawl="search"]')).toHaveTextContent('2');
    expect(gpt.querySelector('[data-crawl="training"]')).toHaveTextContent('3');
    expect(gpt.querySelector('[data-crawl="agent"]')).toHaveTextContent('1');
    expect(gpt).toHaveTextContent('1 tagged without referrer');
  });

  it('flags frequent crawls with few referrals and compares with search', () => {
    render(AiVisibility, { report: report() });
    const claude = screen.getByText('Claude').closest('tr')!;
    expect(claude).toHaveTextContent(/crawled often, few visits/i);
    const comparison = screen.getByRole('table', { name: 'Source comparison' });
    expect(within(comparison).getByText('AI assistants').closest('tr')).toHaveTextContent('25.0%');
    expect(within(comparison).getByText('Traditional search').closest('tr')).toHaveTextContent('33.3%');
    expect(screen.getByRole('table', { name: 'Traditional search engines' })).toHaveTextContent('Google');
    expect(screen.getByRole('table', { name: 'Traditional search engines' })).toHaveTextContent('/organic');
    expect(screen.getByText('Copilot').closest('tr')).toHaveTextContent('Unknown');
  });

  it('shows crawl-only search engines without inventing referrals', () => {
    render(AiVisibility, { report: report({ search: [] }) });
    const cells = within(screen.getByText('Google').closest('tr')!).getAllByRole('cell');
    expect(cells[0]).toHaveTextContent(/^0$/);
    expect(cells[4]).toHaveTextContent(/^7$/);
  });

  it('labels unknowns, lost referrers and inference limits', () => {
    render(AiVisibility, { report: report() });
    expect(document.body).toHaveTextContent('CCBot');
    expect(document.body).toHaveTextContent(/1 direct session landed on a deep page/i);
    expect(document.body).toHaveTextContent('Citations are inferred, not observed.');
  });

  it('keeps assistant declines visible when current activity falls to zero', () => {
    render(AiVisibility, { report: report({
      platforms: [platform('Claude', { referrals: totals({ priorSessions: 3, growth: -1 }) })],
      unknowns: { ...report().unknowns, unattributedAiCrawls: [], otherAiReferralSessions: 0 }
    }) });
    const row = screen.getByText('Claude').closest('tr');
    expect(row).toHaveTextContent('0 sessions');
    expect(row).toHaveTextContent('-100%');
  });

  it('shows an empty state rather than zeros when nothing was observed', () => {
    render(AiVisibility, {
      report: report({
        platforms: ['ChatGPT', 'Claude', 'Perplexity', 'Gemini', 'Copilot', 'Grok', 'Other AI'].map((n) => platform(n)),
        unknowns: { unattributedAiCrawls: [], otherAiReferralSessions: 0, directSessions: 0, directDeepLinkSessions: 0, otherReferralSessions: 0 }
      })
    });
    expect(document.body).toHaveTextContent(/No AI assistant referrals or crawls/i);
  });
});
