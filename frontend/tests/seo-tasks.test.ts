import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import SeoTasks from '../src/lib/components/SeoTasks.svelte';
import type { SeoTask, SeoTaskDetail } from '../src/lib/api.ts';

function task(overrides: Partial<SeoTask> = {}): SeoTask {
  return {
    id: 't1', source: 'google', kind: 'quickWin', subject: 'striking distance', status: 'open',
    snoozedUntil: null, potentialClicks: 24.3,
    recommendedAction: 'Rewrite the title and meta description of the ranking page.',
    supportingQueries: ['striking distance'], supportingPages: ['https://x.test/a'], evidence: {},
    occurrences: 3, firstPeriodTo: '2026-10-01', lastPeriodFrom: '2026-11-20', lastPeriodTo: '2026-12-17',
    completedAt: null, createdAt: '2026-10-02T00:00:00Z', updatedAt: '2026-12-18T00:00:00Z',
    ...overrides
  };
}

const window = (clicks: number) => ({
  from: '2026-11-01', to: '2026-11-28', days: 28, coveredDays: 28, clicks, impressions: 2800,
  clicksPerDay: clicks / 28, impressionsPerDay: 100, ctr: clicks / 2800, position: 7
});

function detail(overrides: Partial<SeoTaskDetail> = {}): SeoTaskDetail {
  return {
    ...task({ status: 'completed', completedAt: '2026-11-29T00:00:00Z' }),
    history: [
      { action: 'created', note: null, periodFrom: '2026-09-04', periodTo: '2026-10-01', potentialClicks: 20, createdAt: '2026-10-02T00:00:00Z' },
      { action: 'completed', note: 'New title shipped', periodFrom: null, periodTo: null, potentialClicks: null, createdAt: '2026-11-29T00:00:00Z' }
    ],
    followUp: {
      status: 'measured', windowDays: 28, minCoverage: 0.8, before: window(28), after: window(56),
      change: { clicksPerDay: 1, clicksPerDayRatio: 1, impressionsPerDay: 0, position: 0 },
      interpretation: 'observational',
      note: 'Before/after comparison of what the search engine reported. This does not show that the action was the cause.'
    },
    ...overrides
  };
}

function props(overrides: Record<string, unknown> = {}) {
  return {
    tasks: [task(), task({ id: 't2', kind: 'decayingPage', subject: 'https://x.test/old', potentialClicks: 168, supportingQueries: [], supportingPages: ['https://x.test/old'] })],
    onrefresh: vi.fn(async () => {}),
    onaction: vi.fn(async () => {}),
    loadDetail: vi.fn(async () => detail()),
    ...overrides
  };
}

describe('SeoTasks', () => {
  afterEach(cleanup);

  it('keeps history available without write controls for viewers', () => {
    render(SeoTasks, props({ canEdit: false }));
    expect(screen.queryByText('Update from findings')).toBeNull();
    expect(screen.queryByText('Mark done')).toBeNull();
    expect(screen.getAllByText('History')).toHaveLength(2);
  });

  it('lists open tasks by potential clicks with support and a recommended action', () => {
    render(SeoTasks, props());
    const items = screen.getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('/old');
    expect(items[0]).toHaveTextContent('Sustained decay');
    expect(items[0]).toHaveTextContent('≈168 clicks');
    expect(items[1]).toHaveTextContent('striking distance');
    expect(items[1]).toHaveTextContent('Rewrite the title');
    expect(items[1]).toHaveTextContent('Seen in 3 periods');
    expect(screen.getByText(/estimates rank work; they are not forecasts/i)).toBeInTheDocument();
  });

  it('sends snooze, dismiss and complete actions with an optional note', async () => {
    const p = props();
    render(SeoTasks, p);
    const item = screen.getAllByRole('listitem')[1];
    await fireEvent.input(within(item).getByLabelText('Note'), { target: { value: 'after launch' } });
    await fireEvent.click(within(item).getByRole('button', { name: 'Snooze 30 days' }));
    expect(p.onaction).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), { action: 'snooze', days: 30, note: 'after launch' });
    await fireEvent.click(within(item).getByRole('button', { name: 'Dismiss' }));
    expect(p.onaction).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), { action: 'dismiss' });
    await fireEvent.click(within(item).getByRole('button', { name: 'Mark done' }));
    expect(p.onaction).toHaveBeenCalledWith(expect.objectContaining({ id: 't1' }), { action: 'complete' });
  });

  it('filters by status and shows a done task’s history and observational follow-up', async () => {
    const p = props({ tasks: [task(), task({ id: 't3', status: 'completed', completedAt: '2026-11-29T00:00:00Z' })] });
    render(SeoTasks, p);
    expect(screen.getAllByRole('listitem')).toHaveLength(1);
    await fireEvent.click(screen.getByRole('button', { name: /Done \(1\)/ }));
    const item = screen.getByRole('listitem');
    await fireEvent.click(within(item).getByRole('button', { name: 'Follow-up' }));
    expect(p.loadDetail).toHaveBeenCalledWith(expect.objectContaining({ id: 't3' }));
    expect(await screen.findByText('New title shipped')).toBeInTheDocument();
    expect(screen.getByText(/1\.0 → 2\.0 clicks\/day/)).toBeInTheDocument();
    expect(screen.getByText(/does not show that the action was the cause/)).toBeInTheDocument();
    expect(screen.queryByText(/caused by|thanks to/i)).not.toBeInTheDocument();
  });

  it('explains pending follow-ups and surfaces action errors', async () => {
    const p = props({
      tasks: [task({ status: 'completed' })],
      loadDetail: vi.fn(async () => detail({ followUp: { ...detail().followUp!, status: 'pending', change: null } })),
      onaction: vi.fn(async () => { throw new Error('forbidden'); })
    });
    render(SeoTasks, p);
    await fireEvent.click(screen.getByRole('button', { name: /Done \(1\)/ }));
    await fireEvent.click(screen.getByRole('button', { name: 'Follow-up' }));
    expect(await screen.findByText(/after 28 days of synced data/i)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Reopen' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('forbidden');
  });

  it('shows an empty state and refreshes from current findings', async () => {
    const p = props({ tasks: [] });
    render(SeoTasks, p);
    expect(screen.getByText(/No open SEO tasks/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Update from findings' }));
    expect(p.onrefresh).toHaveBeenCalled();
  });
});
