import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render } from '@testing-library/svelte';
import PortfolioControls from '../src/lib/components/rollup/PortfolioControls.svelte';
import { ApiClient } from '../src/lib/api';
import { filterPortfolio, pinFirst, portfolioFilters, resolvePortfolioFilter, type Portfolio } from '../src/lib/portfolio';
import { PortfolioRequests } from '../src/lib/portfolio';
import { portfolioTotals } from '../src/lib/ui';

const site = (id: string, name: string, visitors: number) => ({
  id,
  name,
  overview: { visitors, pageViews: visitors * 2, currentOnline: 0, previousVisitors: visitors }
});
const sites = [site('a', 'Alpha', 10), site('b', 'Beta', 20), site('c', 'Gamma', 40)];
const portfolio: Portfolio = {
  favorites: ['b', 'gone'],
  groups: [
    { id: 'g1', name: 'Clients', siteIds: ['a', 'b', 'removed'] },
    { id: 'g2', name: 'Empty', siteIds: [] }
  ]
};

describe('portfolio organization', () => {
  afterEach(() => cleanup());
  it('rejects stale reads and resumes polling after overlapping edits including failure', async () => {
    const requests = new PortfolioRequests();
    const first = requests.read()!;
    const latest = requests.read()!;
    expect(latest()).toBe(true);
    expect(first()).toBe(false);
    let finish!: () => void;
    const pin = requests.write(() => new Promise<void>(resolve => { finish = resolve; }));
    await expect(requests.write(async () => { throw new Error('duplicate'); })).rejects.toThrow('duplicate');
    expect(requests.read()).toBeUndefined();
    finish();
    await pin;
    expect(latest()).toBe(false);
    expect(requests.read()!()).toBe(true);
  });
  it('publishes slow reads even when another poll has started', () => {
    const requests = new PortfolioRequests();
    const slow = requests.read()!;
    const poll = requests.read()!;
    expect(slow()).toBe(true);
    expect(poll()).toBe(true);
    expect(slow()).toBe(false);
  });
  it('can rename a surviving group after the last membership disappears', async () => {
    const onsave = vi.fn();
    const ui = render(PortfolioControls, { sites: [], portfolio, filter: 'group:g2',
      onfilter: vi.fn(), onsave, ondelete: vi.fn() });
    expect(ui.getByRole('button', { name: 'Delete group Empty' })).toBeEnabled();
    await fireEvent.click(ui.getByRole('button', { name: 'Edit group Empty' }));
    await fireEvent.input(ui.getByRole('textbox'), { target: { value: 'Archive' } });
    await fireEvent.click(ui.getByRole('button', { name: 'Save group' }));
    expect(onsave).toHaveBeenCalledWith({ id: 'g2', name: 'Archive', siteIds: [] });
  });
  it('renders visible counts and keeps a failed edit without allowing conflicting actions', async () => {
    const onsave = vi.fn().mockRejectedValue(new Error('Duplicate name'));
    const ui = render(PortfolioControls, { sites: sites.map(s => ({ ...s, domain: `${s.id}.example.test` })),
      portfolio, filter: 'group:g1', onfilter: vi.fn(), onsave, ondelete: vi.fn() });
    expect(ui.getByRole('option', { name: 'Clients (2)' })).toBeTruthy();
    expect(ui.getByRole('option', { name: 'Ungrouped (1)' })).toBeTruthy();
    await fireEvent.click(ui.getByRole('button', { name: 'Edit group Clients' }));
    await fireEvent.click(ui.getByRole('button', { name: 'Save group' }));
    expect(await ui.findByRole('alert')).toHaveTextContent('Duplicate name');
    expect(onsave).toHaveBeenCalledWith({ id: 'g1', name: 'Clients', siteIds: ['a', 'b'] });
    expect(ui.getByRole('button', { name: 'Delete group Clients' })).toBeDisabled();
  });
  it('keeps pending edits but drops sites revoked while the editor is open', async () => {
    const onsave = vi.fn().mockResolvedValue({ id: 'g1', name: 'Renamed', siteIds: ['a'] });
    const visible = sites.map(s => ({ ...s, domain: `${s.id}.example.test` }));
    const ui = render(PortfolioControls, { sites: visible, portfolio, filter: 'group:g1',
      onfilter: vi.fn(), onsave, ondelete: vi.fn() });
    await fireEvent.click(ui.getByRole('button', { name: 'Edit group Clients' }));
    await fireEvent.input(ui.getByRole('textbox'), { target: { value: 'Renamed' } });
    await ui.rerender({ sites: visible.filter(s => s.id !== 'b') });
    expect(ui.queryByRole('checkbox', { name: /Beta/ })).toBeNull();
    await fireEvent.click(ui.getByRole('button', { name: 'Save group' }));
    expect(onsave).toHaveBeenCalledWith({ id: 'g1', name: 'Renamed', siteIds: ['a'] });
  });
  it('filters the site list and totals together', () => {
    const clients = filterPortfolio(sites, portfolio, 'group:g1');
    expect(clients.map((s) => s.id)).toEqual(['a', 'b']);
    expect(portfolioTotals(clients.map((s) => s.overview)).visitors).toBe(30);
    expect(filterPortfolio(sites, portfolio, 'favorites').map((s) => s.id)).toEqual(['b']);
    expect(filterPortfolio(sites, portfolio, 'all')).toHaveLength(3);
  });

  it('lists ungrouped sites and ignores ids the user can no longer see', () => {
    expect(filterPortfolio(sites, portfolio, 'ungrouped').map((s) => s.id)).toEqual(['c']);
    expect(filterPortfolio(sites, portfolio, 'group:g2')).toEqual([]);
    const filters = portfolioFilters(sites, portfolio);
    expect(filters.find((f) => f.value === 'group:g1')?.count).toBe(2);
    expect(filters.find((f) => f.value === 'favorites')?.count).toBe(1);
    expect(filters.find((f) => f.value === 'ungrouped')?.count).toBe(1);
  });

  it('falls back to all sites when the selected group no longer exists', () => {
    expect(resolvePortfolioFilter('group:deleted', portfolio)).toBe('all');
    expect(resolvePortfolioFilter('group:g1', portfolio)).toBe('group:g1');
    expect(resolvePortfolioFilter('nonsense', portfolio)).toBe('all');
    expect(resolvePortfolioFilter('favorites', portfolio)).toBe('favorites');
  });

  it('keeps pinned sites first without disturbing the chosen order', () => {
    expect(pinFirst(sites, ['c']).map((s) => s.id)).toEqual(['c', 'a', 'b']);
    expect(pinFirst(sites, []).map((s) => s.id)).toEqual(['a', 'b', 'c']);
  });
});

describe('portfolio API client', () => {
  it('calls the per-user endpoints and surfaces failures', async () => {
    const calls: Array<[string, RequestInit]> = [];
    const fetcher = vi.fn(async (url: string, init: RequestInit) => {
      calls.push([url, init]);
      if (url.endsWith('/portfolios') && init.method === 'POST') return new Response(JSON.stringify({ message: 'resource already exists' }), { status: 400 });
      if (url.endsWith('/portfolio')) return Response.json({ favorites: ['a'], groups: [] });
      return new Response(null, { status: 204 });
    });
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch);
    await expect(api.portfolio()).resolves.toEqual({ favorites: ['a'], groups: [] });
    await api.setFavorite('a', true);
    await api.setFavorite('a', false);
    await expect(api.createPortfolioGroup('Clients', ['a'])).rejects.toThrow('resource already exists');
    await api.deletePortfolioGroup('g1');
    expect(calls.map(([url, init]) => `${init.method ?? 'GET'} ${url}`)).toEqual([
      'GET /api/portfolio',
      'PUT /api/sites/a/favorite',
      'DELETE /api/sites/a/favorite',
      'POST /api/portfolios',
      'DELETE /api/portfolios/g1'
    ]);
  });
});
