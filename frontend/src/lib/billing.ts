import type { BillingStatus } from './api';

export interface PlanAlert {
  tone: 'warn' | 'danger';
  text: string;
}

/**
 * What the dashboard says about the plan. The plan itself lives on the account page, so the
 * dashboard speaks up only when something needs doing: a failed payment, or today's page views
 * near or past a limited plan's allowance. Unlimited and comfortably-within-limit plans get nothing.
 */
export function planAlert(status: BillingStatus): PlanAlert | null {
  const plan = status.plan;
  if (!status.enabled || !plan) return null;
  // Checked whatever the effective plan is: an admin grant can sit on top of a lapsing subscription.
  if (status.subscriptionStatus === 'past_due') {
    return { tone: 'danger', text: 'Your last subscription payment didn’t go through. Update your billing details.' };
  }
  // null is unlimited; a zero allowance is over as soon as one page view arrives.
  const limit = plan.dailyPageViews;
  if (limit === null || limit === undefined) return null;
  const used = status.usage?.pageViewsToday ?? 0;
  if (used > limit || (limit > 0 && used === limit)) {
    return {
      tone: 'danger',
      text: `You’ve ${used > limit ? 'gone over' : 'reached'} today’s ${limit.toLocaleString()} page views on the ${plan.name} plan. Page views are still being collected.`
    };
  }
  if (limit > 0 && used / limit >= 0.8) return { tone: 'warn', text: `You’ve used ${Math.floor((used / limit) * 100)}% of today’s page views on the ${plan.name} plan.` };
  return null;
}
