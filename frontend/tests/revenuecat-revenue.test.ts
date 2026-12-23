import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProviderRevenue from '../src/lib/components/insights/StripeRevenue.svelte';
import { ApiClient, type ProviderRevenueStatus } from '../src/lib/api.ts';

// Authorization values are generated per run with no fixed prefix; nothing here is a real credential.
const authValue = () => crypto.randomUUID().replaceAll('-', '') + crypto.randomUUID().replaceAll('-', '');
const pending = (): ProviderRevenueStatus => ({
  connected: true,
  canEdit: true,
  secretConfigured: false,
  liveMode: false,
  webhookPath: `/api/integrations/revenuecat/${crypto.randomUUID()}/webhook`,
  events: ['INITIAL_PURCHASE', 'RENEWAL', 'NON_RENEWING_PURCHASE', 'CANCELLATION'],
  connectedAt: '2026-12-20T10:00:00Z',
  lastEventAt: null,
  pendingRefunds: 0
});

afterEach(cleanup);

describe('RevenueCat revenue panel', () => {
  it('uses RevenueCat wording, refuses API keys and stores the authorization value', async () => {
    const status = pending();
    const onConnect = vi.fn().mockResolvedValueOnce(status).mockResolvedValueOnce({ ...status, secretConfigured: true });
    render(ProviderRevenue, {
      provider: 'revenuecat',
      load: () => Promise.resolve({ connected: false, canEdit: true }),
      onConnect,
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect(await screen.findByRole('heading', { name: 'RevenueCat sales and refunds' })).toBeTruthy();
    expect(screen.getByText(/never charges customers/i)).toBeTruthy();
    await fireEvent.click(await screen.findByRole('button', { name: 'Connect RevenueCat' }));
    expect(onConnect).toHaveBeenCalledWith(null, false);
    await screen.findByText(`https://app.example.test${status.webhookPath}`);
    expect(screen.getByText(/Integrations → Webhooks/)).toBeTruthy();
    expect(screen.getByText('Sandbox environment')).toBeTruthy();

    const input = screen.getByLabelText('Authorization header value') as HTMLInputElement;
    expect(input.type).toBe('password');
    for (const bad of [`sk_${authValue()}`, `appl_${authValue()}`, 'short']) {
      await fireEvent.input(input, { target: { value: bad } });
      await fireEvent.click(screen.getByRole('button', { name: 'Save authorization value' }));
      expect(onConnect).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('alert').textContent).toMatch(/API key/);
    }

    const value = authValue();
    await fireEvent.input(input, { target: { value } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save authorization value' }));
    expect(onConnect).toHaveBeenLastCalledWith(value, false);
    await screen.findByText('Waiting for the first event.');
    expect(input.value).toBe('');
    expect(document.body.textContent).not.toContain(value);
  });

  it('reports RevenueCat load failures', async () => {
    render(ProviderRevenue, {
      provider: 'revenuecat',
      load: () => Promise.reject(new Error('offline')),
      onConnect: vi.fn(),
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect((await screen.findByRole('alert')).textContent).toContain('RevenueCat status could not be loaded');
  });

  it('calls the RevenueCat integration endpoints with the authorization value', async () => {
    const fetcher = vi.fn().mockImplementation(async () => new Response(JSON.stringify({ connected: false, canEdit: true }), { status: 200, headers: { 'content-type': 'application/json' } }));
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch);
    const value = authValue();
    await api.providerRevenue('revenuecat', 'site-1');
    await api.connectProviderRevenue('revenuecat', 'site-1', value, false);
    await api.disconnectProviderRevenue('revenuecat', 'site-1');
    expect(fetcher.mock.calls.map(([url, init]) => [String(url), init?.method ?? 'GET'])).toEqual([
      ['/api/sites/site-1/integrations/revenuecat', 'GET'],
      ['/api/sites/site-1/integrations/revenuecat', 'PUT'],
      ['/api/sites/site-1/integrations/revenuecat', 'DELETE']
    ]);
    expect(JSON.parse(fetcher.mock.calls[1][1].body)).toEqual({ authorizationHeader: value, liveMode: false });
  });
});
