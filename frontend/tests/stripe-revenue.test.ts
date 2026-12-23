import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import StripeRevenue from '../src/lib/components/insights/StripeRevenue.svelte';
import type { StripeRevenueStatus } from '../src/lib/api.ts';

// Signing secrets are generated per run; nothing here is a real credential.
const secret = () => `whsec_${crypto.randomUUID().replaceAll('-', '')}`;
const connected = (overrides: Partial<StripeRevenueStatus> = {}): StripeRevenueStatus => ({
  connected: true,
  canEdit: true,
  secretConfigured: true,
  liveMode: false,
  webhookPath: `/api/integrations/stripe/${crypto.randomUUID()}/webhook`,
  events: ['checkout.session.completed', 'invoice.paid', 'refund.created'],
  connectedAt: '2026-12-20T10:00:00Z',
  lastEventAt: '2026-12-21T10:00:00Z',
  lastEventType: 'invoice.paid',
  lastStatus: 'recorded',
  lastError: null,
  pendingRefunds: 1,
  ...overrides
});

afterEach(cleanup);

describe('StripeRevenue', () => {
  it('issues the endpoint URL, then accepts a signing secret but never an API key', async () => {
    const value = secret();
    const pending = connected({ secretConfigured: false, lastEventAt: null, pendingRefunds: 0 });
    const onConnect = vi.fn().mockResolvedValueOnce(pending).mockResolvedValueOnce({ ...pending, secretConfigured: true });
    render(StripeRevenue, {
      load: () => Promise.resolve({ connected: false, canEdit: true }),
      onConnect,
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    expect(await screen.findByText(/never charges customers/i)).toBeTruthy();
    await fireEvent.click(await screen.findByRole('button', { name: 'Connect Stripe' }));
    expect(onConnect).toHaveBeenCalledWith(null, false);
    await screen.findByText(`https://app.example.test${pending.webhookPath}`);

    const input = screen.getByLabelText('Webhook signing secret') as HTMLInputElement;
    expect(input.type).toBe('password');
    await fireEvent.input(input, { target: { value: `sk_${crypto.randomUUID()}` } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save signing secret' }));
    expect(onConnect).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('alert').textContent).toContain('whsec_');

    await fireEvent.input(input, { target: { value } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save signing secret' }));
    expect(onConnect).toHaveBeenLastCalledWith(value, false);
    await screen.findByText('Waiting for the first event.');
    const replacement = secret();
    expect(input.value).toBe('');
    onConnect.mockResolvedValueOnce({ ...pending, secretConfigured: true });
    await fireEvent.input(screen.getByLabelText('Webhook signing secret'), { target: { value: replacement } });
    await fireEvent.click(screen.getByRole('button', { name: 'Replace signing secret' }));
    expect(onConnect).toHaveBeenLastCalledWith(replacement, false);
    expect(input.value).toBe('');
    expect(document.body.textContent).not.toContain(value);
  });

  it('shows status, pending refunds and errors, and disconnects after confirmation', async () => {
    const onDisconnect = vi.fn().mockResolvedValue({ connected: false, canEdit: true });
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(StripeRevenue, {
      load: () => Promise.resolve(connected({ lastStatus: 'rejected', lastError: 'refunds would exceed the conversion amount' })),
      onConnect: vi.fn(),
      onDisconnect,
      apiOrigin: 'https://app.example.test'
    });
    expect(await screen.findByText(/Sandbox \(test mode\)/)).toBeTruthy();
    expect(screen.getByText(/1 refund waiting for its sale/)).toBeTruthy();
    expect(screen.getByText(/refunds would exceed/)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Disconnect' }));
    expect(onDisconnect).toHaveBeenCalled();
    await screen.findByRole('button', { name: 'Connect Stripe' });
  });

  it('is read-only for viewers and reports load failures', async () => {
    render(StripeRevenue, {
      load: () => Promise.resolve(connected({ canEdit: false })),
      onConnect: vi.fn(),
      onDisconnect: vi.fn(),
      apiOrigin: 'https://app.example.test'
    });
    await screen.findByText('Sandbox (test mode)');
    expect(screen.queryByText('Webhook endpoint')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Disconnect' })).toBeNull();
    cleanup();

    const load = vi.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValue({ connected: false, canEdit: false });
    render(StripeRevenue, { load, onConnect: vi.fn(), onDisconnect: vi.fn(), apiOrigin: 'https://app.example.test' });
    expect((await screen.findByRole('alert')).textContent).toContain('Stripe status could not be loaded');
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2));
    expect(await screen.findByText(/Not connected/)).toBeTruthy();
    expect(screen.queryByLabelText('Webhook signing secret')).toBeNull();
  });
});
