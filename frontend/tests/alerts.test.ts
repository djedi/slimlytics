import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient } from '../src/lib/api';
import { describeThreshold, notificationStatus, type AlertRule, type AlertRuleList, type AlertNotification } from '../src/lib/alerts';
import AlertSettings from '../src/lib/components/account/AlertSettings.svelte';

// Disposable fixtures only; no customer data.
const rule = (kind: AlertRule['kind'], extra: Partial<AlertRule> = {}): AlertRule => ({
  kind,
  label: kind,
  unit: kind === 'trafficDrop' ? 'percent' : 'none',
  enabled: false,
  threshold: kind === 'trafficDrop' ? 50 : 1,
  cooldownMinutes: 360,
  channel: 'inApp',
  webhookUrl: null,
  state: null,
  ...extra
});

const notification = (status: AlertNotification['status']): AlertNotification => ({
  id: `n-${status}`,
  siteId: 'site-a',
  siteName: 'Fixture A',
  kind: 'trafficDrop',
  transition: 'triggered',
  channel: 'webhook',
  title: 'Traffic down 90% in the last day',
  status,
  attempts: status === 'failed' ? 6 : 1,
  lastError: status === 'failed' ? 'webhook returned HTTP 503' : null,
  nextAttemptAt: '2026-12-21T00:00:00Z',
  createdAt: '2026-12-21T00:00:00Z',
  deliveredAt: null,
  readAt: null
});

function fakeApi(rules: AlertRuleList, notifications: AlertNotification[]) {
  const calls: { url: string; method: string; body?: unknown }[] = [];
  const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
    calls.push({ url, method: init.method ?? 'GET', body: init.body ? JSON.parse(String(init.body)) : undefined });
    const json = (value: unknown) => new Response(JSON.stringify(value), { status: 200, headers: { 'content-type': 'application/json' } });
    if (url.endsWith('/alerts')) return json(rules);
    if (url.includes('/alerts/')) return json({ ...rules.rules[0], ...(calls.at(-1)?.body as object) });
    if (url.endsWith('/retry')) return json({ ...notifications[0], status: 'pending' });
    return json({ notifications, unread: notifications.length });
  });
  const api = new ApiClient('/api', fetcher as unknown as typeof fetch, false);
  return { api, calls };
}

afterEach(cleanup);

describe('alert helpers', () => {
  it('describes thresholds in their unit', () => {
    expect(describeThreshold(rule('trafficDrop'))).toBe('50%');
    expect(describeThreshold(rule('staleTracking', { unit: 'hours', threshold: 24 }))).toBe('24 hours');
    expect(describeThreshold(rule('firstVisitor'))).toBe('');
  });

  it('explains delivery state', () => {
    expect(notificationStatus(notification('failed'))).toContain('Failed after 6 attempts');
    expect(notificationStatus(notification('pending'))).toContain('Retrying');
    expect(notificationStatus({ ...notification('delivered'), deliveredAt: '2026-12-21T00:00:00Z' })).toBe('Delivered');
  });
});

describe('AlertSettings', () => {
  it('removes previous site controls when the next site fails to load', async () => {
    const { api } = fakeApi({ siteId: 'a', canUseWebhook: true, rules: [rule('trafficDrop')] }, []);
    render(AlertSettings, { api, sites: [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }] });
    await screen.findByRole('checkbox');
    vi.spyOn(api, 'alertRules').mockRejectedValue(new Error('Offline'));
    await fireEvent.change(screen.getByLabelText('Site for alerts'), { target: { value: 'b' } });
    await screen.findByText('Offline');
    expect(screen.queryByRole('checkbox')).toBeNull();
  });
  it('opts in to an alert with its threshold and cooldown', async () => {
    const { api, calls } = fakeApi({ siteId: 'site-a', canUseWebhook: true, rules: [rule('trafficDrop')] }, []);
    render(AlertSettings, { api, sites: [{ id: 'site-a', name: 'Fixture A' }] });
    const toggle = await screen.findByRole('checkbox', { name: /trafficDrop/ });
    expect(toggle).not.toBeChecked();
    await fireEvent.click(toggle);
    await waitFor(() => expect(calls.some((c) => c.method === 'PUT')).toBe(true));
    const put = calls.find((c) => c.method === 'PUT')!;
    expect(put.url).toBe('/api/sites/site-a/alerts/trafficDrop');
    expect(put.body).toMatchObject({ enabled: true, threshold: 50, cooldownMinutes: 360, channel: 'inApp' });
  });

  it('hides webhooks from viewers', async () => {
    const { api } = fakeApi({ siteId: 'site-a', canUseWebhook: false, rules: [rule('trafficDrop', { enabled: true })] }, []);
    render(AlertSettings, { api, sites: [{ id: 'site-a', name: 'Fixture A' }] });
    expect(await screen.findByRole('checkbox', { name: /trafficDrop/ })).toBeChecked();
    expect(screen.getByRole('option', { name: 'In app' })).toBeTruthy();
    expect(screen.queryByRole('option', { name: 'Webhook' })).toBeNull();
  });

  it('lets the owner retry a failed delivery', async () => {
    const { api, calls } = fakeApi({ siteId: 'site-a', canUseWebhook: true, rules: [] }, [notification('failed')]);
    render(AlertSettings, { api, sites: [{ id: 'site-a', name: 'Fixture A' }] });
    expect(await screen.findByText(/webhook returned HTTP 503/)).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(calls.some((c) => c.url === '/api/account/notifications/n-failed/retry' && c.method === 'POST')).toBe(true));
  });
});
