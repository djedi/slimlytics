import type { RevenueAttributionReport } from './api.ts';

/** Page-local: only override reports whose reads overlapped a successful save. */
export class RevenueSettings {
  private writes = new Map<string, { enabled: boolean }>();

  saved(site: string, enabled: boolean) {
    this.writes.set(site, { enabled });
  }

  beginRead(site: string) {
    const before = this.writes.get(site);
    return (report: RevenueAttributionReport) => {
      const latest = this.writes.get(site);
      return latest && latest !== before ? { ...report, enabled: latest.enabled } : report;
    };
  }
}
