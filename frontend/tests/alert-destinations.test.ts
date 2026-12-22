import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient } from '../src/lib/api';
import {
  deliveryStatus,
  destinationInput,
  destinationStatus,
  validateDraft,
  type AlertDestination,
  type DestinationDraft
} from '../src/lib/alertDestinations';
import AlertDestinations from '../src/lib/components/account/AlertDestinations.svelte';

// Disposable fixtures only: every token is generated per run; no customer data.
const token = (length: number) => {
  let out = '';
  while (out.length < length) out += crypto.randomUUID().replaceAll('-', '');
  return out.slice(0, length);
};

const destination = (extra: Partial<AlertDestination> = {}): AlertDestination => ({
  id: `d-${token(6)}`,
  kind: 'slack',
  name: 'Ops',
  target: 'hooks.slack.com',
  status: 'active',
  siteIds: [],
  kinds: [],
  transitions: ['triggered', 'recovered'],
  consecutiveFailures: 0,
  lastDeliveredAt: null,
  lastError: null,
  createdAt: '2026-12-21T00:00:00Z',
  revokedAt: null,
  recentDeliveries: [],
  ...extra
});

const draft = (extra: Partial<DestinationDraft> = {}): DestinationDraft => ({
  kind: 'slack',
  name: 'Ops',
  url: '',
  botToken: '',
  chatId: '',
  siteIds: [],
  kinds: [],
  transitions: ['triggered', 'recovered'],
  ...extra
});

function fakeApi(destinations: AlertDestination[], respond?: (url: string, method: string, body: unknown) => Response | undefined) {
  const calls: { url: string; method: string; body?: unknown }[] = [];
  const fetcher = vi.fn(async (url: string, init: RequestInit = {}) => {
    const method = init.method ?? 'GET';
    const body = init.body ? JSON.parse(String(init.body)) : undefined;
    calls.push({ url, method, body });
    const custom = respond?.(url, method, body);
    if (custom) return custom;
    const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { 'content-type': 'application/json' } });
    if (method === 'GET') return json({ destinations, limit: 20 });
    if (url.endsWith('/test')) return json({ deliveryId: 'x', status: 'pending' }, 202);
    if (url.endsWith('/revoke')) return json({ ...destinations[0], status: 'revoked' });
    if (method === 'POST') return json({ ...destination({ kind: body.kind, name: body.name }), signingSecret: body.kind === 'webhook' ? 'fixture-secret-shown-once' : undefined }, 201);
    if (method === 'PATCH') return json({ ...destinations[0], status: body.enabled === false ? 'disabled' : 'active' });
    return new Response(null, { status: 204 });
  });
  const api = new ApiClient('/api', fetcher as unknown as typeof fetch, false);
  return { api, calls };
}

afterEach(cleanup);

describe('destination helpers', () => {
  it('validates each service before sending anything', () => {
    const slack = `https://hooks.slack.com/services/T${token(8)}/B${token(8)}/${token(24)}`;
    expect(validateDraft(draft({ url: slack }))).toBe('');
    expect(validateDraft(draft({ url: 'https://example.com/services/a/b/c' }))).toMatch(/Slack/);
    expect(validateDraft(draft({ kind: 'discord', url: slack }))).toMatch(/Discord/);
    expect(validateDraft(draft({ kind: 'discord', url: `https://discord.com/api/webhooks/123456/${token(40)}` }))).toBe('');
    const bot = `123456:${token(35)}`;
    expect(validateDraft(draft({ kind: 'telegram', botToken: bot, chatId: '-1001' }))).toBe('');
    expect(validateDraft(draft({ kind: 'telegram', botToken: 'nope', chatId: '1' }))).toMatch(/bot token/i);
    expect(validateDraft(draft({ kind: 'telegram', botToken: bot, chatId: 'a b' }))).toMatch(/chat/i);
    expect(validateDraft(draft({ kind: 'webhook', url: 'http://hooks.example.com/x' }))).toMatch(/https/);
    expect(validateDraft(draft({ kind: 'webhook', url: 'https://hooks.example.com/x' }))).toBe('');
    expect(validateDraft(draft({ name: ' ', url: slack }))).toMatch(/name/i);
    expect(validateDraft(draft({ url: slack, transitions: [] }))).toMatch(/at least one/);
  });

  it('sends only the fields a service needs', () => {
    const bot = `123456:${token(35)}`;
    expect(destinationInput(draft({ kind: 'telegram', botToken: ` ${bot} `, chatId: '-1', url: 'leftover' }))).toEqual({
      kind: 'telegram',
      name: 'Ops',
      botToken: bot,
      chatId: '-1',
      siteIds: [],
      kinds: [],
      transitions: ['triggered', 'recovered']
    });
    expect(destinationInput(draft({ url: 'https://hooks.slack.com/services/a/b/c', botToken: 'x' }))).not.toHaveProperty('botToken');
  });

  it('explains destination and delivery state', () => {
    expect(destinationStatus(destination({ status: 'disabled', lastError: 'destination rejected the delivery (HTTP 404)' }))).toMatch(/Paused.*404/);
    expect(destinationStatus(destination({ status: 'revoked' }))).toMatch(/Revoked/);
    const base = { id: 'x', isTest: false, title: 'T', nextAttemptAt: '2026-12-21T00:05:00Z', createdAt: '2026-12-21T00:00:00Z', deliveredAt: null };
    expect(deliveryStatus({ ...base, status: 'pending', attempts: 1, lastError: 'rate limited (HTTP 429)' })).toMatch(/Retrying.*rate limited/);
    expect(deliveryStatus({ ...base, status: 'failed', attempts: 5, lastError: 'destination returned HTTP 500' })).toMatch(/Failed after 5/);
    expect(deliveryStatus({ ...base, status: 'delivered', attempts: 1, lastError: null, isTest: true })).toBe('Test delivered');
  });
});

describe('AlertDestinations', () => {
  it('blocks creation until the initial list arrives', async () => {
    const { api } = fakeApi([]);
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    const list = api.alertDestinations.bind(api);
    vi.spyOn(api, 'alertDestinations').mockImplementationOnce(() => pending.then(list));
    render(AlertDestinations, { api, sites: [] });
    const add = screen.getByRole('button', { name: 'Add destination' });
    expect(add).toBeDisabled();
    release();
    await screen.findByText(/No destinations yet/);
    expect(add).toBeEnabled();
  });

  it('adds a Slack destination with filters and never redisplays the URL', async () => {
    const { api, calls } = fakeApi([]);
    render(AlertDestinations, { api, sites: [
      { id: 'site-a', name: 'Fixture A', canManageKeys: true },
      { id: 'site-b', name: 'Viewer', canManageKeys: false }
    ] });
    await screen.findByText(/No destinations yet/);
    const url = `https://hooks.slack.com/services/T${token(8)}/B${token(8)}/${token(24)}`;
    await fireEvent.input(screen.getByLabelText('Destination name'), { target: { value: 'Ops' } });
    await fireEvent.input(screen.getByLabelText('Slack webhook URL'), { target: { value: url } });
    expect(screen.queryByLabelText('Only Viewer')).toBeNull();
    await fireEvent.click(screen.getByLabelText('Only Fixture A'));
    await fireEvent.click(screen.getByLabelText('Recoveries'));
    await fireEvent.click(screen.getByRole('button', { name: 'Add destination' }));
    await waitFor(() => expect(calls.some((c) => c.method === 'POST')).toBe(true));
    const post = calls.find((c) => c.method === 'POST')!;
    expect(post.url).toBe('/api/account/alert-destinations');
    expect(post.body).toMatchObject({ kind: 'slack', name: 'Ops', url, siteIds: ['site-a'], transitions: ['triggered'] });
    await waitFor(() => expect((screen.getByLabelText('Slack webhook URL') as HTMLInputElement).value).toBe(''));
    expect(document.body.textContent).not.toContain(url);
  });

  it('shows a webhook signing secret once', async () => {
    const { api } = fakeApi([]);
    render(AlertDestinations, { api, sites: [] });
    await screen.findByText(/No destinations yet/);
    await fireEvent.change(screen.getByLabelText('Destination type'), { target: { value: 'webhook' } });
    await fireEvent.input(screen.getByLabelText('Destination name'), { target: { value: 'Pager' } });
    await fireEvent.input(screen.getByLabelText('Webhook URL'), { target: { value: 'https://hooks.example.com/in' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add destination' }));
    expect(await screen.findByText('fixture-secret-shown-once')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Hide secret' }));
    expect(screen.queryByText('fixture-secret-shown-once')).toBeNull();
  });

  it('blocks invalid input locally', async () => {
    const { api, calls } = fakeApi([]);
    render(AlertDestinations, { api, sites: [] });
    await screen.findByText(/No destinations yet/);
    await fireEvent.input(screen.getByLabelText('Destination name'), { target: { value: 'Ops' } });
    await fireEvent.input(screen.getByLabelText('Slack webhook URL'), { target: { value: 'https://evil.example.com/x' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add destination' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/Slack/);
    expect(calls.some((c) => c.method === 'POST')).toBe(false);
  });

  it('tests, pauses and revokes a destination', async () => {
    const existing = destination({ id: 'dest-1' });
    const { api, calls } = fakeApi([existing]);
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(AlertDestinations, { api, sites: [] });
    await screen.findByText('Ops');
    await fireEvent.click(screen.getByRole('button', { name: 'Send test' }));
    await screen.findByText(/Test queued/);
    await fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    await waitFor(() => expect(calls.some((c) => c.method === 'PATCH' && (c.body as { enabled: boolean }).enabled === false)).toBe(true));
    await fireEvent.click(screen.getByRole('button', { name: 'Revoke' }));
    await waitFor(() => expect(calls.some((c) => c.url === '/api/account/alert-destinations/dest-1/revoke')).toBe(true));
  });

  it('reports a rate-limited test', async () => {
    const { api } = fakeApi([destination({ id: 'dest-2' })], (url) =>
      url.endsWith('/test')
        ? new Response(JSON.stringify({ error: { code: 'rate_limited', message: 'rate limited' } }), { status: 429, headers: { 'content-type': 'application/json' } })
        : undefined
    );
    render(AlertDestinations, { api, sites: [] });
    await screen.findByText('Ops');
    await fireEvent.click(screen.getByRole('button', { name: 'Send test' }));
    expect(await screen.findByRole('alert')).toBeTruthy();
  });
});
