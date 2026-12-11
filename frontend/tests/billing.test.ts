import { describe, expect, it } from 'vitest';
import { planAlert } from '../src/lib/billing';
import type { BillingStatus } from '../src/lib/api';

const free = { id: 'free', name: 'Free', sites: 1, dailyPageViews: 3000, monthlyPriceCents: 0, annualPriceCents: 0, currency: 'usd' };
const unlimited = { ...free, id: 'unlimited', name: 'Unlimited', sites: null, dailyPageViews: null };
const status = (overrides: Partial<BillingStatus>): BillingStatus => ({
  enabled: true,
  plan: free,
  planSource: 'default',
  usage: { sites: 1, pageViewsToday: 1200 },
  ...overrides
});

describe('dashboard plan alert', () => {
  it('stays out of the way while the plan needs nothing', () => {
    expect(planAlert({ enabled: false })).toBeNull();
    expect(planAlert(status({}))).toBeNull();
    expect(planAlert(status({ plan: unlimited, planSource: 'admin', usage: { sites: 40, pageViewsToday: 900_000 } }))).toBeNull();
    expect(planAlert(status({ planSource: 'stripe', subscriptionStatus: 'active', usage: { sites: 1, pageViewsToday: 2399 } }))).toBeNull();
  });

  it('warns as daily page views near the limit, and when they pass it', () => {
    expect(planAlert(status({ usage: { sites: 1, pageViewsToday: 2550 } }))).toEqual({
      tone: 'warn',
      text: 'You’ve used 85% of today’s page views on the Free plan.'
    });
    expect(planAlert(status({ usage: { sites: 1, pageViewsToday: 3000 } }))).toEqual({
      tone: 'danger',
      text: `You’ve reached today’s ${(3000).toLocaleString()} page views on the Free plan. Page views are still being collected.`
    });
    expect(planAlert(status({ usage: { sites: 1, pageViewsToday: 3001 } }))?.text).toMatch(/^You’ve gone over today’s /);
    expect(planAlert(status({ usage: { sites: 1, pageViewsToday: 2999 } }))?.text).toBe('You’ve used 99% of today’s page views on the Free plan.');
    const none = { ...free, dailyPageViews: 0 };
    expect(planAlert(status({ plan: none, usage: { sites: 1, pageViewsToday: 0 } }))).toBeNull();
    expect(planAlert(status({ plan: none, usage: { sites: 1, pageViewsToday: 1 } }))?.tone).toBe('danger');
  });

  it('flags a payment that did not go through', () => {
    expect(planAlert(status({ planSource: 'stripe', subscriptionStatus: 'past_due' }))?.tone).toBe('danger');
    expect(planAlert(status({ planSource: 'stripe', subscriptionStatus: 'past_due' }))?.text).toMatch(/payment/);
    expect(planAlert(status({ plan: unlimited, planSource: 'admin', subscriptionStatus: 'past_due' }))?.tone).toBe('danger');
  });
});
