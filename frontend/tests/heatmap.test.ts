import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import Heatmap from '../src/lib/components/insights/Heatmap.svelte';
import HeatmapSettings from '../src/lib/components/HeatmapSettings.svelte';
import { ApiClient, type HeatmapReport, type Site } from '../src/lib/api';

function report(overrides: Partial<HeatmapReport> = {}): HeatmapReport {
  return {
    from: '2026-12-01', to: '2026-12-07',
    pages: ['/', '/pricing'], path: '/pricing', viewport: 'desktop',
    viewports: [
      { viewport: 'mobile', views: null }, { viewport: 'tablet', views: null },
      { viewport: 'desktop', views: 100 }, { viewport: 'wide', views: null }
    ],
    columns: 10, rows: 20, minViews: 20, minCount: 5, retentionDays: 90,
    sufficient: true, views: 100,
    clicks: [{ row: 2, column: 5, views: 40 }, { row: 3, column: 0, views: 5 }],
    clicksWithheld: true,
    scroll: Array.from({ length: 20 }, (_, row) => ({ row, views: row < 10 ? 100 : row < 15 ? 50 : null })),
    ...overrides
  };
}
const site = (overrides: Partial<Site> = {}): Site => ({
  id: crypto.randomUUID(), name: 'Example', domain: 'example.test', writeKey: crypto.randomUUID(), canManageKeys: true,
  antiAdblockServer: 'caddy', antiAdblockJsPath: '/abcdef.js', antiAdblockBeaconPath: '/abcdef', heatmapPaths: [], ...overrides
});

afterEach(cleanup);

describe('Heatmap', () => {
  it('draws the whole grid and names clicked areas by position and share', () => {
    const { container } = render(Heatmap, { report: report(), onFilter: vi.fn() });
    const cells = container.querySelectorAll('.grid .cell');
    expect(cells).toHaveLength(200);
    expect(container.querySelectorAll('.grid .cell[data-step]')).toHaveLength(2);
    expect(cells[25].getAttribute('data-step')).toBe('5');
    expect(cells[25].getAttribute('title')).toBe('10–15% down, 50–60% across: 40 views (40%)');
    const table = screen.getByRole('table', { name: 'Most clicked areas' });
    expect(within(table).getAllByRole('row')[1].textContent).toContain('40%');
  });

  it('shows withheld data as withheld, never as zero', () => {
    render(Heatmap, { report: report(), onFilter: vi.fn() });
    const rows = within(screen.getByRole('table', { name: 'Scroll reach' })).getAllByRole('row');
    expect(rows[1].textContent).toContain('100%');
    expect(within(rows[20]).getAllByRole('cell')[1].textContent).toBe('Fewer than 5 views');
    expect(screen.getByText(/Some areas with fewer than 5 views are hidden/)).toBeTruthy();
  });

  it('draws nothing below the minimum sample', () => {
    const { container } = render(Heatmap, { report: report({ sufficient: false, views: null, clicks: [], scroll: [], clicksWithheld: false }), onFilter: vi.fn() });
    expect(container.querySelector('.cell')).toBeNull();
    expect(screen.queryByRole('table')).toBeNull();
    expect(screen.getByText(/Fewer than 20 sampled views/)).toBeTruthy();
  });

  it('explains that heatmaps are off until a page is enabled', () => {
    render(Heatmap, { report: report({ pages: [], path: null, sufficient: false, views: null, clicks: [], scroll: [] }), onFilter: vi.fn() });
    expect(screen.getByText(/Heatmaps are off/)).toBeTruthy();
    expect(screen.queryByLabelText('Page')).toBeNull();
  });

  it('switches page and screen size, letting a new page pick its own screen size', async () => {
    const onFilter = vi.fn();
    render(Heatmap, { report: report(), onFilter });
    await fireEvent.change(screen.getByLabelText('Page'), { target: { value: '/' } });
    expect(onFilter).toHaveBeenLastCalledWith({ path: '/', viewport: null });
    await fireEvent.change(screen.getByLabelText('Screen width'), { target: { value: 'mobile' } });
    expect(onFilter).toHaveBeenLastCalledWith({ path: '/pricing', viewport: 'mobile' });
  });

  it('offers a retry when loading fails', async () => {
    const onRetry = vi.fn();
    render(Heatmap, { report: null, loadFailed: true, onFilter: vi.fn(), onRetry });
    await fireEvent.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Retry' }));
    expect(onRetry).toHaveBeenCalled();
  });
});

describe('HeatmapSettings', () => {
  it('saves one exact path per line and shows the matching script attribute', async () => {
    const save = vi.fn(async () => {});
    const { rerender } = render(HeatmapSettings, { site: site(), save });
    expect(screen.queryByText(/data-heatmap-pages/)).toBeNull();
    await fireEvent.input(screen.getByLabelText(/Public pages/), { target: { value: ' /\n/pricing\n' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save heatmap pages' }));
    expect(save).toHaveBeenCalledWith(['/', '/pricing']);
    await rerender({ site: site({ heatmapPaths: ['/', '/pricing'] }), save });
    expect(screen.getByText('data-heatmap-pages="/,/pricing" data-heatmap-sample="0.1"')).toBeTruthy();
  });

  it('turns everything off with one confirmed action', async () => {
    const save = vi.fn(async () => {});
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    render(HeatmapSettings, { site: site({ heatmapPaths: ['/'] }), save });
    const off = screen.getByRole('button', { name: 'Turn off and delete data' });
    await fireEvent.click(off);
    expect(save).not.toHaveBeenCalled();
    await fireEvent.click(off);
    expect(save).toHaveBeenCalledWith([]);
    expect(confirm).toHaveBeenCalledTimes(2);
  });

  it('confirms before removing a page, because its data is deleted', async () => {
    const save = vi.fn(async () => {});
    vi.spyOn(window, 'confirm').mockReturnValue(false);
    render(HeatmapSettings, { site: site({ heatmapPaths: ['/', '/pricing'] }), save });
    await fireEvent.input(screen.getByLabelText(/Public pages/), { target: { value: '/' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save heatmap pages' }));
    expect(save).not.toHaveBeenCalled();
  });

  it('shows why a page was refused, and is read-only for viewers', async () => {
    const save = vi.fn(async () => { throw new Error('/login: not allowed'); });
    const { unmount } = render(HeatmapSettings, { site: site(), save });
    await fireEvent.input(screen.getByLabelText(/Public pages/), { target: { value: '/login' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save heatmap pages' }));
    expect((await screen.findByRole('alert')).textContent).toContain('/login: not allowed');
    unmount();
    render(HeatmapSettings, { site: site({ canManageKeys: false, heatmapPaths: ['/'] }), save });
    expect((screen.getByLabelText(/Public pages/) as HTMLTextAreaElement).disabled).toBe(true);
    expect(screen.queryByRole('button', { name: 'Turn off and delete data' })).toBeNull();
  });
});

describe('ApiClient heatmaps', () => {
  const respond = (status: number, body: unknown) =>
    vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } }));

  it('requests one page and screen size', async () => {
    const fetcher = respond(200, report());
    await new ApiClient('/api', fetcher, false).heatmap('s1', '2026-12-01..2026-12-07', { path: '/pricing', viewport: 'mobile' });
    expect(String(fetcher.mock.calls[0][0])).toBe('/api/sites/s1/heatmaps?from=2026-12-01&to=2026-12-07&path=%2Fpricing&viewport=mobile');
  });

  it('replaces the enabled pages and surfaces refusals', async () => {
    const fetcher = respond(200, site({ heatmapPaths: ['/'] }));
    const updated = await new ApiClient('/api', fetcher, false).updateHeatmapPages('s1', ['/']);
    expect(updated.heatmapPaths).toEqual(['/']);
    expect(fetcher.mock.calls[0][1]?.body).toBe('{"paths":["/"]}');
    await expect(new ApiClient('/api', respond(403, { error: 'forbidden' }), false).updateHeatmapPages('s1', [])).rejects.toThrow();
  });
});
