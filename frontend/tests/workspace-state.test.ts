import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiClient, ApiError, type Site } from '../src/lib/api';
import {
  WorkspaceSnapshots,
  isSessionExpired,
  needsTrackingWarning,
  workspaceStatus
} from '../src/lib/workspace-state';
import WorkspaceState from '../src/lib/components/WorkspaceState.svelte';

// Disposable fixtures only; no customer data.
const site = (id: string, visitors?: number): Site => ({
  id,
  name: `Fixture ${id}`,
  domain: `${id}.example.test`,
  writeKey: 'wk_fixture',
  antiAdblockServer: 'caddy',
  antiAdblockJsPath: '/a.js',
  antiAdblockBeaconPath: '/b',
  overview:
    visitors === undefined
      ? undefined
      : ({ visitors, pageViews: visitors, change: 0 } as unknown as Site['overview'])
});

describe('workspaceStatus', () => {
  it('shows a skeleton before the first answer', () => {
    expect(workspaceStatus({ loading: true, loaded: false, error: '', sites: [] })).toBe('loading');
    expect(workspaceStatus({ loading: false, loaded: false, error: '', sites: [] })).toBe('loading');
  });
  it('offers onboarding only after a successful empty result', () => {
    expect(workspaceStatus({ loading: false, loaded: true, error: '', sites: [] })).toBe('empty');
  });
  it('never treats a failed load as an empty workspace', () => {
    expect(workspaceStatus({ loading: false, loaded: true, error: 'Illegal invocation', sites: [] })).toBe('error');
  });
  it('reports an expired session separately from other failures', () => {
    expect(workspaceStatus({ loading: false, loaded: true, error: 'x', sites: [], expired: true })).toBe('reauth');
  });
  it('is ready with sites', () => {
    expect(workspaceStatus({ loading: false, loaded: true, error: '', sites: [site('a')] })).toBe('ready');
  });
});

describe('isSessionExpired', () => {
  it('recognises 401s only', () => {
    expect(isSessionExpired(new ApiError(401, 'no'))).toBe(true);
    expect(isSessionExpired(new ApiError(500, 'no'))).toBe(false);
    expect(isSessionExpired(new TypeError('Failed to fetch'))).toBe(false);
  });
});

describe('WorkspaceSnapshots', () => {
  it('returns stale data only for the same account and query, with its timestamp', () => {
    const cache = new WorkspaceSnapshots();
    const at = new Date('2026-12-01T10:00:00Z');
    cache.remember('acct-1', '28|human', [site('a', 3)], at);
    expect(cache.recall('acct-1', '28|human')).toEqual({ sites: [site('a', 3)], at });
    expect(cache.recall('acct-2', '28|human')).toBeNull();
    expect(cache.recall('acct-1', '7|human')).toBeNull();
    expect(cache.recall(undefined, '28|human')).toBeNull();
  });
  it('never stores data without an account and forgets everything on clear', () => {
    const cache = new WorkspaceSnapshots();
    cache.remember(undefined, 'q', [site('a')]);
    expect(cache.recall(undefined, 'q')).toBeNull();
    cache.remember('acct-1', 'q', [site('a')]);
    cache.clear();
    expect(cache.recall('acct-1', 'q')).toBeNull();
  });
  it('replaces the previous account snapshot so another account cannot read it', () => {
    const cache = new WorkspaceSnapshots();
    cache.remember('acct-1', 'q', [site('a')]);
    cache.remember('acct-2', 'q', [site('b')]);
    expect(cache.recall('acct-1', 'q')).toBeNull();
  });
});

describe('needsTrackingWarning', () => {
  it('warns when every site loaded and none recorded a visit', () => {
    expect(needsTrackingWarning([site('a', 0), site('b', 0)], false)).toBe(true);
  });
  it('stays quiet while stats load, when any are missing, or with traffic', () => {
    expect(needsTrackingWarning([site('a', 0)], true)).toBe(false);
    expect(needsTrackingWarning([site('a', 0), site('b')], false)).toBe(false);
    expect(needsTrackingWarning([site('a', 0), site('b', 2)], false)).toBe(false);
    expect(needsTrackingWarning([], false)).toBe(false);
  });
});

describe('WorkspaceState component', () => {
  afterEach(cleanup);

  it('renders a skeleton, not onboarding, while loading', () => {
    render(WorkspaceState, { status: 'loading', error: '', onretry: vi.fn(), onadd: vi.fn() });
    expect(screen.getByRole('status', { name: 'Loading your sites' })).toBeInTheDocument();
    expect(screen.queryByText('No sites yet')).not.toBeInTheDocument();
  });

  it('renders onboarding for a genuinely empty workspace', async () => {
    const onadd = vi.fn();
    render(WorkspaceState, { status: 'empty', error: '', onretry: vi.fn(), onadd });
    await fireEvent.click(screen.getByRole('button', { name: 'Add your first site' }));
    expect(onadd).toHaveBeenCalled();
  });

  it('renders a retryable failure without onboarding', async () => {
    const onretry = vi.fn();
    render(WorkspaceState, { status: 'error', error: 'Illegal invocation', onretry, onadd: vi.fn() });
    expect(screen.getByRole('alert')).toHaveTextContent('couldn’t load your sites');
    expect(screen.getByRole('alert')).toHaveTextContent('Illegal invocation');
    expect(screen.queryByText('No sites yet')).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onretry).toHaveBeenCalled();
  });

  it('labels stale data with when it was loaded', () => {
    render(WorkspaceState, {
      status: 'error',
      error: 'offline',
      staleAt: new Date('2026-12-01T10:00:00Z'),
      onretry: vi.fn(),
      onadd: vi.fn()
    });
    const time = screen.getByText(/Showing data from/).querySelector('time');
    expect(time?.getAttribute('datetime')).toBe('2026-12-01T10:00:00.000Z');
  });

  it('shows the tracking warning as a status, separate from errors and onboarding', () => {
    render(WorkspaceState, { status: 'ready', error: '', trackingWarning: true, onretry: vi.fn(), onadd: vi.fn() });
    expect(screen.getByRole('status')).toHaveTextContent('No visits recorded');
    expect(screen.getByRole('link', { name: 'Tracking setup' })).toHaveAttribute('href', '/docs#tracking-setup');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('asks to sign in again when the session expired', () => {
    render(WorkspaceState, { status: 'reauth', error: '', onretry: vi.fn(), onadd: vi.fn() });
    expect(screen.getByRole('link', { name: 'Sign in again' })).toHaveAttribute('href', '/login');
    expect(screen.queryByText('No sites yet')).not.toBeInTheDocument();
  });
});

describe('#131 regression: recovery without reload', () => {
  it('a failed site list becomes an error, and a retry on the same client recovers', async () => {
    let broken = true;
    const browserFetch = async function (this: unknown) {
      if (broken) throw new TypeError("Failed to execute 'fetch' on 'Window': Illegal invocation");
      return Response.json([site('a')]);
    };
    const api = new ApiClient('/api', browserFetch);
    let error = '';
    let sites: Site[] = [];
    const load = async () => {
      try {
        sites = await api.sites();
        error = '';
      } catch (reason) {
        error = (reason as Error).message;
      }
    };
    await load();
    expect(workspaceStatus({ loading: false, loaded: true, error, sites })).toBe('error');
    broken = false;
    await load();
    expect(workspaceStatus({ loading: false, loaded: true, error, sites })).toBe('ready');
  });
});
