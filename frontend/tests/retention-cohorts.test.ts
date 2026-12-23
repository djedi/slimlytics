import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import RetentionCohorts from '../src/lib/components/insights/RetentionCohorts.svelte';
import { ApiClient, type RetentionCell, type RetentionCohort, type RetentionCohortsReport } from '../src/lib/api';

const KEYS = ['30m-2h', '2h-6h', '6h-12h'] as const;
const rated = (key: string, eligible: number, returned: number): RetentionCell => ({ key, status: 'available', eligible, returned, rate: returned / eligible });
const withheld = (status: RetentionCell['status'], eligible: number | null = null) =>
  KEYS.map((key): RetentionCell => ({ key, status, eligible, returned: null, rate: null }));

const complete: RetentionCohort = {
  date: '2026-12-20', status: 'complete', reason: null, visitors: 45,
  intervals: [rated('30m-2h', 40, 10), rated('2h-6h', 30, 0), { key: '6h-12h', status: 'insufficient', eligible: 12, returned: null, rate: null }]
};
const inProgress: RetentionCohort = { date: '2026-12-21', status: 'incomplete', reason: 'in-progress', visitors: 9, intervals: withheld('incomplete') };
const expired: RetentionCohort = { date: '2026-12-19', status: 'unavailable', reason: 'retention', visitors: null, intervals: withheld('unavailable') };

function report(overrides: Partial<RetentionCohortsReport> = {}): RetentionCohortsReport {
  return {
    from: '2026-12-19',
    to: '2026-12-21',
    timezone: 'UTC',
    minEligible: 20,
    inactivityMinutes: 30,
    intervals: [
      { key: '30m-2h', startMinutes: 30, endMinutes: 120 },
      { key: '2h-6h', startMinutes: 120, endMinutes: 360 },
      { key: '6h-12h', startMinutes: 360, endMinutes: 720 }
    ],
    summary: complete.intervals,
    cohorts: [expired, complete, inProgress],
    longTerm: (['next-day', 'next-week', 'next-month'] as const).map((key) => ({ key, status: 'unavailable', reason: 'identifier-rotation' })),
    ...overrides
  };
}

afterEach(cleanup);
const row = (name: string) => within(screen.getByRole('table')).getByRole('rowheader', { name: new RegExp(name) }).closest('tr')!;

describe('RetentionCohorts', () => {
  it('shows each rate with its eligible denominator, and a real zero as 0%', () => {
    render(RetentionCohorts, { report: report() });
    const cells = within(row('2026-12-20')).getAllByRole('cell').map((cell) => cell.textContent!.replace(/\s+/g, ' ').trim());
    expect(cells).toEqual(['45', '25% 10 of 40', '0% 0 of 30', 'Too few 12 of 20 needed']);
    expect(row('All complete days').textContent).toContain('25%');
  });

  it('marks unfinished days as incomplete and never as zero', () => {
    render(RetentionCohorts, { report: report() });
    const text = row('2026-12-21').textContent!;
    expect(text.match(/Incomplete/g)).toHaveLength(3);
    expect(text).not.toContain('%');
  });

  it('says days outside retention are unavailable', () => {
    render(RetentionCohorts, { report: report() });
    expect(screen.getByText(/1 day is unavailable/).textContent).toContain('retention');
    expect(within(screen.getByRole('table')).queryByText('2026-12-19')).toBeNull();
  });

  it('shows next-day, next-week and next-month retention as unavailable and explains why', () => {
    render(RetentionCohorts, { report: report() });
    const list = screen.getByRole('list', { name: 'Retention across days' });
    for (const name of ['Next day', 'Next week', 'Next month'])
      expect(within(list).getByText(name).closest('li')!.textContent).toContain('Unavailable');
    expect(screen.getByText(/identifiers? .*midnight UTC/i)).toBeTruthy();
  });

  it('explains an empty period without a table but keeps the unavailable notice', () => {
    render(RetentionCohorts, { report: report({ cohorts: [{ ...complete, visitors: 0, intervals: withheld('insufficient', 0) }], summary: withheld('insufficient', 0) }) });
    expect(screen.queryByRole('table')).toBeNull();
    expect(screen.getByText(/No eligible visits/)).toBeTruthy();
    expect(screen.getByRole('list', { name: 'Retention across days' })).toBeTruthy();
  });

  it('offers a retry when loading fails', async () => {
    const onRetry = vi.fn();
    render(RetentionCohorts, { report: null, loadFailed: true, onRetry });
    expect(screen.getByRole('alert').textContent).toContain('Return cohorts could not be loaded');
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onRetry).toHaveBeenCalled();
  });
});

describe('ApiClient.retentionCohorts', () => {
  const respond = (status: number, body: unknown) =>
    vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } }));

  it('requests the report for the selected dates', async () => {
    const fetcher = respond(200, report());
    await new ApiClient('/api', fetcher, false).retentionCohorts('s1', '2026-12-19..2026-12-21');
    expect(String(fetcher.mock.calls[0][0])).toBe('/api/sites/s1/retention-cohorts?from=2026-12-19&to=2026-12-21');
  });

  it('surfaces a refused request instead of inventing data', async () => {
    const fetcher = respond(404, { error: 'not found' });
    await expect(new ApiClient('/api', fetcher, false).retentionCohorts('s1', 7)).rejects.toThrow();
  });
});
