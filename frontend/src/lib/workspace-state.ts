import { ApiError, type Site } from './api';

/**
 * What the All sites page may show. Onboarding ("No sites yet") is only for a site list the
 * server actually returned empty; a failed request must never look like an empty workspace.
 */
export type WorkspaceStatus = 'loading' | 'error' | 'reauth' | 'empty' | 'ready';

export function workspaceStatus(input: {
  loading: boolean;
  /** At least one site-list request has finished, successfully or not. */
  loaded: boolean;
  error: string;
  sites: Site[];
  expired?: boolean;
}): WorkspaceStatus {
  if (input.expired) return 'reauth';
  if (input.loading || !input.loaded) return 'loading';
  if (input.error) return 'error';
  return input.sites.length ? 'ready' : 'empty';
}

/** The server rejected the session (after the client already tried a refresh). */
export function isSessionExpired(reason: unknown): boolean {
  return reason instanceof ApiError && reason.status === 401;
}

/**
 * Sites with stats loaded, yet none recorded a single visit or page view in the range:
 * the tracker is probably not installed. This is a warning, not onboarding or an error.
 */
export function needsTrackingWarning(sites: Site[], summariesPending: boolean): boolean {
  if (summariesPending || !sites.length) return false;
  return sites.every((item) => item.overview && !item.overview.visitors && !item.overview.pageViews);
}

export interface WorkspaceSnapshot {
  sites: Site[];
  at: Date;
}

/**
 * The last successful site list, kept in memory only (never in storage) and handed back only
 * to the same account for the same query, so stale data can't leak across accounts or ranges.
 * Holding a single snapshot means switching account drops the previous one.
 */
export class WorkspaceSnapshots {
  private entry: { account: string; query: string; snapshot: WorkspaceSnapshot } | null = null;

  remember(account: string | undefined, query: string, sites: Site[], at = new Date()) {
    if (!account) return;
    this.entry = { account, query, snapshot: { sites: plainCopy(sites), at } };
  }

  recall(account: string | undefined, query: string): WorkspaceSnapshot | null {
    const entry = this.entry;
    if (!account || !entry || entry.account !== account || entry.query !== query) return null;
    return { sites: structuredClone(entry.snapshot.sites), at: entry.snapshot.at };
  }

  clear() {
    this.entry = null;
  }
}

/** Svelte state proxies can't be structured-cloned; copy through JSON first. */
function plainCopy<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}
