import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient } from '../src/lib/api';
import { agentKeyInput, describeSites, emptyKeyDraft, validateKeyDraft, type AgentKey } from '../src/lib/agentKeys';
import AgentKeys from '../src/lib/components/account/AgentKeys.svelte';

const sites = [
  { id: crypto.randomUUID(), name: 'Shop' },
  { id: crypto.randomUUID(), name: 'Blog' }
];

describe('agent key drafts', () => {
  it('default to read-only with no site chosen', () => {
    const draft = emptyKeyDraft();
    expect(draft.scopes).toEqual(['sites:read', 'analytics:read']);
    expect(draft.siteIds).toEqual([]);
    expect(draft.allSites).toBe(false);
    expect(validateKeyDraft({ ...draft, name: 'Agent' })).toMatch(/choose at least one site/i);
  });

  it('send an explicit site list, or an explicit all-sites opt-in, never both', () => {
    const one = agentKeyInput({ ...emptyKeyDraft(), name: ' Agent ', siteIds: [sites[0].id] });
    expect(one).toEqual({ name: 'Agent', expiresInDays: 90, scopes: ['sites:read', 'analytics:read'], siteIds: [sites[0].id] });
    const all = agentKeyInput({ ...emptyKeyDraft(), name: 'Agent', siteIds: [sites[0].id], allSites: true });
    expect(all).toEqual({ name: 'Agent', expiresInDays: 90, scopes: ['sites:read', 'analytics:read'], allSites: true });
    expect(validateKeyDraft({ ...emptyKeyDraft(), name: '', siteIds: [sites[0].id] })).toMatch(/name/i);
    expect(validateKeyDraft({ ...emptyKeyDraft(), name: 'x', siteIds: [sites[0].id], scopes: [] })).toMatch(/permission/i);
  });

  it('describe which sites a key reaches, including keys from before site selection', () => {
    const base = { id: 'k', name: 'k', tokenPrefix: 'slyt_abc', scopes: [], expiresAt: '', createdAt: '' };
    expect(describeSites({ ...base, siteIds: null, allSites: true } as AgentKey, sites)).toBe('All sites');
    expect(describeSites({ ...base, siteIds: [sites[1].id], allSites: false } as AgentKey, sites)).toBe('Blog');
    expect(describeSites({ ...base, siteIds: [crypto.randomUUID()], allSites: false } as AgentKey, sites)).toBe('1 site you no longer access');
  });
});

describe('agent keys card', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  function client() {
    const api = new ApiClient('/api', fetch, false);
    const secret = `slyt_${crypto.randomUUID().replaceAll('-', '')}`;
    const keyId = crypto.randomUUID();
    const created: unknown[] = [];
    vi.spyOn(api, 'agentKeys').mockResolvedValue([
      { id: keyId, name: 'Reporter', tokenPrefix: 'slyt_abcdefg', scopes: ['analytics:read', 'sites:read'], siteIds: [sites[0].id], allSites: false, lastUsedAt: null, expiresAt: '2027-01-01T00:00:00Z', createdAt: '2026-12-01T00:00:00Z' }
    ]);
    vi.spyOn(api, 'createAgentKey').mockImplementation(async (input) => {
      created.push(input);
      return { id: crypto.randomUUID(), name: input.name, tokenPrefix: secret.slice(0, 12), scopes: input.scopes, siteIds: input.siteIds ?? null, allSites: !!input.allSites, token: secret, expiresAt: '', createdAt: '' };
    });
    const revoke = vi.spyOn(api, 'revokeAgentKey').mockResolvedValue(undefined);
    vi.spyOn(api, 'agentKeyActivity').mockResolvedValue({
      tokenId: keyId, name: 'Reporter', revoked: false, revokedAt: null,
      events: [
        { at: '2026-12-20T10:00:00Z', action: 'GET /api/sites/{id}/overview', siteId: sites[0].id, outcome: 'allowed', argumentKeys: [] },
        { at: '2026-12-20T09:00:00Z', action: 'analytics_summary', siteId: null, outcome: 'denied', argumentKeys: ['from', 'siteId', 'to'] }
      ]
    });
    return { api, secret, created, revoke, keyId };
  }

  it('creates a read-only key for the chosen site and shows the secret once', async () => {
    const { api, secret, created } = client();
    render(AgentKeys, { api, sites });
    await screen.findByText('Reporter');
    const form = screen.getByRole('form', { name: 'New agent key' });
    await fireEvent.input(within(form).getByLabelText('Key name'), { target: { value: 'Claude' } });
    expect(within(form).getByRole('checkbox', { name: 'Read analytics' })).toBeChecked();
    expect(within(form).getByRole('checkbox', { name: 'Change analytics settings' })).not.toBeChecked();
    await fireEvent.click(within(form).getByRole('button', { name: /Create key/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/choose at least one site/i);
    expect(created).toHaveLength(0);
    await fireEvent.click(within(form).getByRole('checkbox', { name: 'Blog' }));
    await fireEvent.click(within(form).getByRole('button', { name: /Create key/ }));
    await waitFor(() => expect(created).toHaveLength(1));
    expect(created[0]).toMatchObject({ name: 'Claude', siteIds: [sites[1].id], scopes: ['sites:read', 'analytics:read'] });
    expect(created[0]).not.toHaveProperty('allSites');
    expect(await screen.findByText(secret)).toBeInTheDocument();
  });

  it('shows redacted activity and revokes a key', async () => {
    const { api, revoke, keyId } = client();
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    render(AgentKeys, { api, sites });
    const row = (await screen.findByText('Reporter')).closest('li')!;
    expect(row).toHaveTextContent('Shop');
    expect(row).toHaveTextContent('Read-only');
    await fireEvent.click(within(row).getByRole('button', { name: /Activity/ }));
    const log = await screen.findByRole('table', { name: 'Activity for Reporter' });
    expect(log).toHaveTextContent('GET /api/sites/{id}/overview');
    expect(log).toHaveTextContent('Denied');
    expect(log).toHaveTextContent('from, siteId, to');
    await fireEvent.click(within(row).getByRole('button', { name: /Revoke/ }));
    await waitFor(() => expect(revoke).toHaveBeenCalledWith(keyId));
  });
});
