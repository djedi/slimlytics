import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProviderRevenue from '../src/lib/components/insights/StripeRevenue.svelte';
import { ApiClient, type ProviderRevenueStatus } from '../src/lib/api.ts';

// Secret keys are generated per run with no fixed prefix; nothing here is a real credential.
const secretKey = () => `${crypto.randomUUID()}${crypto.randomUUID()}`.replaceAll('-', '');
const pending = (): ProviderRevenueStatus => ({
  connected: true,
  canEdit: true,
  secretConfigured: false,
  liveMode: false,
  webhookPath: `/api/integrations/paddle/${crypto.randomUUID()}/webhook`,
  events: ['transaction.completed', 'adjustment.created', 'adjustment.updated'],
  connectedAt: '2026-12-20T10:00:00Z',
  lastEventAt: null,
  pendingRefunds: 0
});

afterEach(cleanup);

describe('Paddle revenue panel', () => {
  it('uses Paddle wording, refuses API keys and stores the destination secret key', async () => {
    const status = pending();
    const onConnect = vi.fn().mockResolvedValueOnce(status).mockResolvedValueOnce({ ...status, secretConfigured: true });
    render(ProviderRevenue, {
      provider: 'paddle',
      load: () => Promise.resolve({ connected: false, canEdit: true }),
      onConnect,
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect(await screen.findByRole('heading', { name: 'Paddle sales and refunds' })).toBeTruthy();
    expect(screen.getByText(/never charges customers/i)).toBeTruthy();
    await fireEvent.click(await screen.findByRole('button', { name: 'Connect Paddle' }));
    expect(onConnect).toHaveBeenCalledWith(null, false);
    await screen.findByText(`https://app.example.test${status.webhookPath}`);
    expect(screen.getByText(/Notifications → New destination/)).toBeTruthy();

    const input = screen.getByLabelText('Notification secret key') as HTMLInputElement;
    expect(input.type).toBe('password');
    await fireEvent.input(input, { target: { value: `pdl_sdbx_apikey_${secretKey()}` } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save secret key' }));
    expect(onConnect).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('alert').textContent).toMatch(/API key/);

    const value = secretKey();
    await fireEvent.input(input, { target: { value } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save secret key' }));
    expect(onConnect).toHaveBeenLastCalledWith(value, false);
    await screen.findByText('Waiting for the first event.');
    expect(input.value).toBe('');
    expect(document.body.textContent).not.toContain(value);
  });

  it('reports Paddle load failures', async () => {
    render(ProviderRevenue, {
      provider: 'paddle',
      load: () => Promise.reject(new Error('offline')),
      onConnect: vi.fn(),
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect((await screen.findByRole('alert')).textContent).toContain('Paddle status could not be loaded');
  });

  it('calls the Paddle integration endpoints with the secret key', async () => {
    const fetcher = vi.fn().mockImplementation(async () => new Response(JSON.stringify({ connected: false, canEdit: true }), { status: 200, headers: { 'content-type': 'application/json' } }));
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch);
    const value = secretKey();
    await api.providerRevenue('paddle', 'site-1');
    await api.connectProviderRevenue('paddle', 'site-1', value, false);
    await api.disconnectProviderRevenue('paddle', 'site-1');
    expect(fetcher.mock.calls.map(([url, init]) => [String(url), init?.method ?? 'GET'])).toEqual([
      ['/api/sites/site-1/integrations/paddle', 'GET'],
      ['/api/sites/site-1/integrations/paddle', 'PUT'],
      ['/api/sites/site-1/integrations/paddle', 'DELETE']
    ]);
    expect(JSON.parse(fetcher.mock.calls[1][1].body)).toEqual({ secretKey: value, liveMode: false });
  });
});
