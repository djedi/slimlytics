import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient } from '../src/lib/api';
import {
  deliveryStatus,
  describeSchedule,
  type BriefingDelivery,
  type BriefingSettings as Settings,
  type BriefingSubscription
} from '../src/lib/briefings';
import BriefingSettings from '../src/lib/components/account/BriefingSettings.svelte';

// Disposable fixtures only; no customer data.
const subscription = (cadence: 'daily' | 'weekly', extra: Partial<BriefingSubscription> = {}): BriefingSubscription => ({
  cadence,
  enabled: false,
  timezone: 'UTC',
  sendHour: 8,
  weekday: 1,
  aiSummary: false,
  nextRunAt: null,
  lastSentAt: null,
  ...extra
});

const delivery = (status: BriefingDelivery['status']): BriefingDelivery => ({
  id: `d-${status}`,
  cadence: 'weekly',
  subject: 'Weekly report: 10 page views (+5%) across 1 site',
  status,
  attempts: status === 'failed' ? 6 : 0,
  lastError: status === 'failed' ? 'SMTP server replied 451' : null,
  aiSummary: false,
  createdAt: '2026-12-21T00:00:00Z',
  deliveredAt: null,
  nextAttemptAt: '2026-12-21T00:00:00Z'
});

function settings(extra: Partial<Settings> = {}): Settings {
  return {
    email: 'fixture@example.test',
    emailAvailable: true, emailVerified: true,
    aiAvailable: false,
    subscriptions: [subscription('daily'), subscription('weekly')],
    deliveries: [],
    ...extra
  };
}

function fakeApi(list: Settings) {
  const calls: { url: string; method: string; body?: unknown }[] = [];
  const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
    const body = init.body && typeof init.body === 'string' && init.body.startsWith('{') ? JSON.parse(init.body) : undefined;
    calls.push({ url, method: init.method ?? 'GET', body });
    const json = (value: unknown) => new Response(JSON.stringify(value), { status: 200, headers: { 'content-type': 'application/json' } });
    if (url.endsWith('/verification')) return json({ verified: body.code === '012345' });
    if (url.endsWith('/preview')) {
      return json({ cadence: 'daily', subject: 'Daily briefing: 5 page views (new) across 1 site', text: 'TOP ACTION\n  Nothing needs your attention right now.', aiSummary: false, aiInput: { sites: [] }, period: { from: '2026-12-20', to: '2026-12-20', timezone: 'UTC' } });
    }
    if (url.endsWith('/retry')) return json({ id: 'd-failed', status: 'pending' });
    if (url.includes('/unsubscribe')) return json({ unsubscribed: true, cadence: 'weekly' });
    if (url.endsWith('/account/briefings')) return json(list);
    const cadence = url.endsWith('/daily') ? 'daily' : 'weekly';
    return json({ ...subscription(cadence), ...body, nextRunAt: '2026-12-22T15:00:00Z' });
  });
  const api = new ApiClient('/api', fetcher as unknown as typeof fetch, false);
  return { api, calls };
}

afterEach(cleanup);

describe('briefing helpers', () => {
  it('describes the local schedule', () => {
    expect(describeSchedule(subscription('daily', { sendHour: 7, timezone: 'America/Denver' }))).toBe('Every day at 07:00 (America/Denver)');
    expect(describeSchedule(subscription('weekly', { weekday: 5, sendHour: 18 }))).toBe('Every Friday at 18:00 (UTC)');
  });
  it('explains delivery state', () => {
    expect(deliveryStatus(delivery('failed'))).toBe('Failed after 6 attempts: SMTP server replied 451');
    expect(deliveryStatus({ ...delivery('pending'), attempts: 2, lastError: 'timeout' })).toBe('Retrying (attempt 3) after: timeout');
    expect(deliveryStatus(delivery('delivered'))).toBe('Sent');
  });
});

describe('BriefingSettings', () => {
  it('requires mailbox confirmation without automatically enabling reports', async () => {
    const { api } = fakeApi(settings({ emailVerified: false }));
    render(BriefingSettings, { api, timeZone: 'UTC' });
    const toggle = await screen.findByRole('checkbox', { name: 'Daily briefing' });
    expect(toggle).toBeDisabled();
    await fireEvent.click(screen.getByText('Send verification code'));
    await fireEvent.input(await screen.findByLabelText('Verification code'), { target: { value: '012345' } });
    await fireEvent.click(screen.getByText('Verify email'));
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).not.toBeChecked();
  });
  it('opts in with the browser time zone and a chosen hour', async () => {
    const { api, calls } = fakeApi(settings());
    render(BriefingSettings, { api, timeZone: 'Europe/Berlin' });
    const toggle = await screen.findByRole('checkbox', { name: 'Daily briefing' });
    expect(toggle).not.toBeChecked();
    await fireEvent.click(toggle);
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.url).toBe('/api/account/briefings/daily');
    expect(put.body).toMatchObject({ enabled: true, timezone: 'Europe/Berlin', sendHour: 8 });
    expect(await screen.findByText(/Next:/)).toBeTruthy();
  });

  it('hides AI summaries unless the server offers them, and explains missing email', async () => {
    const { api } = fakeApi(settings({ emailAvailable: false }));
    render(BriefingSettings, { api, timeZone: 'UTC' });
    expect(await screen.findByText(/Email delivery is not set up/)).toBeTruthy();
    expect(screen.getByRole('checkbox', { name: 'Daily briefing' })).toBeDisabled();
    expect(screen.queryByRole('checkbox', { name: /AI summary/ })).toBeNull();
  });

  it('offers an opt-in AI summary when available', async () => {
    const { api, calls } = fakeApi(settings({ aiAvailable: true, subscriptions: [subscription('daily'), subscription('weekly', { enabled: true })] }));
    render(BriefingSettings, { api, timeZone: 'UTC' });
    const ai = await screen.findByRole('checkbox', { name: 'Weekly report AI summary' });
    expect(ai).not.toBeChecked();
    await fireEvent.click(ai);
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT' && (c.body as { aiSummary?: boolean }).aiSummary === true)).toBe(true));
  });

  it('does not restore a stale subscription when changing time', async () => {
    const { api, calls } = fakeApi(settings({ subscriptions: [subscription('daily', { enabled: true })] }));
    render(BriefingSettings, { api, timeZone: 'UTC' });
    await fireEvent.change(await screen.findByRole('combobox'), { target: { value: '9' } });
    await waitFor(() => expect(calls.find(c => c.method === 'PUT')?.body).toEqual({ sendHour: 9 }));
  });

  it('previews the email', async () => {
    const { api } = fakeApi(settings());
    render(BriefingSettings, { api, timeZone: 'UTC' });
    await fireEvent.click(await screen.findByRole('button', { name: 'Preview daily briefing' }));
    expect(await screen.findByText(/Nothing needs your attention right now/)).toBeTruthy();
    expect(screen.getByText('Daily briefing: 5 page views (new) across 1 site')).toBeTruthy();
  });

  it('retries a failed delivery', async () => {
    const { api, calls } = fakeApi(settings({ deliveries: [delivery('failed')] }));
    render(BriefingSettings, { api, timeZone: 'UTC' });
    expect(await screen.findByText(/SMTP server replied 451/)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(calls.some((c) => c.url === '/api/account/briefings/deliveries/d-failed/retry' && c.method === 'POST')).toBe(true));
  });
});

describe('unsubscribe', () => {
  it('posts the token without a session', async () => {
    const { api, calls } = fakeApi(settings());
    const result = await api.unsubscribeBriefing('abc.def');
    expect(result.cadence).toBe('weekly');
    expect(calls[0]).toMatchObject({ url: '/api/briefings/unsubscribe?token=abc.def', method: 'POST' });
  });
});
