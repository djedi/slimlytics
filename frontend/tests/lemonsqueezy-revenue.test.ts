import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ProviderRevenue from '../src/lib/components/insights/StripeRevenue.svelte';
import { ApiClient, type ProviderRevenueStatus } from '../src/lib/api.ts';

// Signing secrets are generated per run with no fixed prefix; nothing here is a real credential.
const signingSecret = () => crypto.randomUUID().replaceAll('-', '');
const pending = (): ProviderRevenueStatus => ({
  connected: true,
  canEdit: true,
  secretConfigured: false,
  liveMode: false,
  webhookPath: `/api/integrations/lemonsqueezy/${crypto.randomUUID()}/webhook`,
  events: ['order_created', 'order_refunded', 'subscription_payment_success', 'subscription_payment_refunded'],
  connectedAt: '2026-12-20T10:00:00Z',
  lastEventAt: null,
  pendingRefunds: 0
});

afterEach(cleanup);

describe('Lemon Squeezy revenue panel', () => {
  it('uses Lemon Squeezy wording, refuses API keys and stores the signing secret', async () => {
    const status = pending();
    const onConnect = vi.fn().mockResolvedValueOnce(status).mockResolvedValueOnce({ ...status, secretConfigured: true });
    render(ProviderRevenue, {
      provider: 'lemonsqueezy',
      load: () => Promise.resolve({ connected: false, canEdit: true }),
      onConnect,
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect(await screen.findByRole('heading', { name: 'Lemon Squeezy sales and refunds' })).toBeTruthy();
    expect(screen.getByText(/never charges customers/i)).toBeTruthy();
    await fireEvent.click(await screen.findByRole('button', { name: 'Connect Lemon Squeezy' }));
    expect(onConnect).toHaveBeenCalledWith(null, false);
    await screen.findByText(`https://app.example.test${status.webhookPath}`);
    expect(screen.getByText(/Settings → Webhooks/)).toBeTruthy();
    expect(screen.getByText('Test mode')).toBeTruthy();

    const input = screen.getByLabelText('Webhook signing secret') as HTMLInputElement;
    expect(input.type).toBe('password');
    for (const bad of [`eyJ${signingSecret()}`.slice(0, 40), 'short']) {
      await fireEvent.input(input, { target: { value: bad } });
      await fireEvent.click(screen.getByRole('button', { name: 'Save signing secret' }));
      expect(onConnect).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('alert').textContent).toMatch(/API key/);
    }

    const value = signingSecret();
    await fireEvent.input(input, { target: { value } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save signing secret' }));
    expect(onConnect).toHaveBeenLastCalledWith(value, false);
    await screen.findByText('Waiting for the first event.');
    expect(input.value).toBe('');
    expect(document.body.textContent).not.toContain(value);
  });

  it('reports Lemon Squeezy load failures', async () => {
    render(ProviderRevenue, {
      provider: 'lemonsqueezy',
      load: () => Promise.reject(new Error('offline')),
      onConnect: vi.fn(),
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect((await screen.findByRole('alert')).textContent).toContain('Lemon Squeezy status could not be loaded');
  });

  it('calls the Lemon Squeezy integration endpoints with the signing secret', async () => {
    const fetcher = vi.fn().mockImplementation(async () => new Response(JSON.stringify({ connected: false, canEdit: true }), { status: 200, headers: { 'content-type': 'application/json' } }));
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch);
    const value = signingSecret();
    await api.providerRevenue('lemonsqueezy', 'site-1');
    await api.connectProviderRevenue('lemonsqueezy', 'site-1', value, false);
    await api.disconnectProviderRevenue('lemonsqueezy', 'site-1');
    expect(fetcher.mock.calls.map(([url, init]) => [String(url), init?.method ?? 'GET'])).toEqual([
      ['/api/sites/site-1/integrations/lemonsqueezy', 'GET'],
      ['/api/sites/site-1/integrations/lemonsqueezy', 'PUT'],
      ['/api/sites/site-1/integrations/lemonsqueezy', 'DELETE']
    ]);
    expect(JSON.parse(fetcher.mock.calls[1][1].body)).toEqual({ signingSecret: value, liveMode: false });
  });
});
