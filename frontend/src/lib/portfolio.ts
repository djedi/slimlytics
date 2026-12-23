/** A newer poll supersedes a read only on completion; writes invalidate immediately. */
export class PortfolioRequests {
  private generation = 0;
  private published = 0;
  private pending = 0;

  read() {
    if (this.pending) return;
    const generation = ++this.generation;
    return () => {
      if (generation < this.published) return false;
      this.published = generation;
      return true;
    };
  }

  async write<T>(operation: () => Promise<T>): Promise<T> {
    this.published = ++this.generation;
    this.pending++;
    try {
      return await operation();
    } finally {
      this.pending--;
    }
  }
}

/** Per-user organization of the All sites view: pinned sites and named groups. */
export interface PortfolioGroup {
  id: string;
  name: string;
  siteIds: string[];
  /** White-label branding in brief, when set up; see branding.ts. */
  brand?: { displayName: string; template: 'overview' | 'acquisition' | 'full' } | null;
}

export interface Portfolio {
  favorites: string[];
  groups: PortfolioGroup[];
}

/** `all`, `favorites`, `ungrouped`, or `group:<id>`. */
export type PortfolioFilter = 'all' | 'favorites' | 'ungrouped' | `group:${string}`;

export const EMPTY_PORTFOLIO: Portfolio = { favorites: [], groups: [] };

/** A stored or linked filter that no longer matches anything (a deleted group) falls back to all. */
export function resolvePortfolioFilter(value: string | null | undefined, portfolio: Portfolio): PortfolioFilter {
  if (value === 'favorites' || value === 'ungrouped') return value;
  if (value?.startsWith('group:') && portfolio.groups.some((group) => `group:${group.id}` === value)) {
    return value as PortfolioFilter;
  }
  return 'all';
}

/**
 * The sites a filter shows. Only ids present in `sites` (what the user can currently see)
 * count, so pins or group entries for removed memberships never leak into lists or totals.
 */
export function filterPortfolio<T extends { id: string }>(sites: T[], portfolio: Portfolio, filter: PortfolioFilter): T[] {
  if (filter === 'all') return sites;
  if (filter === 'favorites') {
    const pinned = new Set(portfolio.favorites);
    return sites.filter((site) => pinned.has(site.id));
  }
  if (filter === 'ungrouped') {
    const grouped = new Set(portfolio.groups.flatMap((group) => group.siteIds));
    return sites.filter((site) => !grouped.has(site.id));
  }
  const group = portfolio.groups.find((item) => `group:${item.id}` === filter);
  if (!group) return sites;
  const members = new Set(group.siteIds);
  return sites.filter((site) => members.has(site.id));
}

/** Filter choices with visible-site counts, for the portfolio picker. */
export function portfolioFilters<T extends { id: string }>(sites: T[], portfolio: Portfolio) {
  const option = (value: PortfolioFilter, label: string) => ({
    value,
    label,
    count: filterPortfolio(sites, portfolio, value).length
  });
  return [
    option('all', 'All sites'),
    option('favorites', 'Pinned'),
    ...portfolio.groups.map((group) => option(`group:${group.id}`, group.name)),
    option('ungrouped', 'Ungrouped')
  ];
}

/** Moves pinned sites to the front, keeping the existing order within each part. */
export function pinFirst<T extends { id: string }>(sites: T[], favorites: string[]): T[] {
  const pinned = new Set(favorites);
  return [...sites.filter((site) => pinned.has(site.id)), ...sites.filter((site) => !pinned.has(site.id))];
}
