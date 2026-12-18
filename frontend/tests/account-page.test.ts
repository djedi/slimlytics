import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../src/routes/account/+page.svelte';

vi.mock('$app/env/public', () => ({ PUBLIC_API_BASE_URL: undefined, PUBLIC_DEMO_MODE: undefined }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(() => Promise.resolve()) }));

const unlimited = { id: 'unlimited', name: 'Unlimited', sites: null, dailyPageViews: null, monthlyPriceCents: 0, annualPriceCents: 0, currency: 'usd' };
let billing: unknown;
let portalFails = false;
const calls: string[] = [];
const fetchMock = vi.fn(async (url: string) => {
  calls.push(url);
  if (portalFails && url.endsWith('/billing/portal')) {
    return new Response(JSON.stringify({ error: 'Stripe is unavailable' }), { status: 502, headers: { 'content-type': 'application/json' } });
  }
  const path = url.replace(/^\/api/, '').split('?')[0];
  const json =
    path === '/auth/me' ? { id: 'u1', email: 'owner@example.com' }
    : path === '/billing' ? billing
    : path === '/billing/portal' ? { url: 'https://billing.stripe.test/portal' }
    : path === '/account/integrations/porkbun' ? { configured: false, connected: false }
    : [];
  return new Response(JSON.stringify(json), { status: 200, headers: { 'content-type': 'application/json' } });
});
const values = new Map<string, string>([['slimlytics_token', 'session-token']]);
const assign = vi.fn();

describe('account page', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock);
    vi.stubGlobal('localStorage', { getItem: (key: string) => values.get(key) ?? null, setItem: () => {}, removeItem: () => {} });
    vi.stubGlobal('location', { ...window.location, assign });
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.clearAllMocks();
    calls.length = 0;
    portalFails = false;
  });

  it('shows the plan with usage, and manages billing from here', async () => {
    billing = { enabled: true, plan: unlimited, planSource: 'stripe', interval: 'month', subscriptionStatus: 'active', hasBillingAccount: true, usage: { sites: 4, pageViewsToday: 1234 }, plans: [unlimited] };
    render(Page);
    const card = await screen.findByRole('region', { name: 'Plan and usage' });
    expect(card).toHaveTextContent('Unlimited plan');
    // Locale-aware: some locales group digits with a narrow no-break space.
    const text = (value: string | null) => (value ?? '').replace(/\s+/g, ' ');
    expect(text(card.textContent)).toContain(text(`Unlimited page views · ${(1234).toLocaleString()} today`));
    expect(card.closest('#plan')).not.toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: /Manage billing/ }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith('https://billing.stripe.test/portal'));
  });

  it('shows a failed billing action beside the plan', async () => {
    billing = { enabled: true, plan: unlimited, planSource: 'stripe', hasBillingAccount: true, usage: { sites: 1, pageViewsToday: 0 }, plans: [unlimited] };
    portalFails = true;
    render(Page);
    await fireEvent.click(await screen.findByRole('button', { name: /Manage billing/ }));
    const alert = await screen.findByRole('alert');
    expect(alert.closest('#plan')).not.toBeNull();
  });

  it('has no plan section where billing is off', async () => {
    billing = { enabled: false };
    render(Page);
    await screen.findByText(/owner@example.com/);
    await waitFor(() => expect(calls.some((url) => url.endsWith('/billing'))).toBe(true));
    expect(screen.queryByRole('region', { name: 'Plan and usage' })).toBeNull();
  });
});
