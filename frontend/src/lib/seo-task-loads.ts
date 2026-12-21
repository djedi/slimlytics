/** Tracks the newest task-list intent for each site so stale responses cannot replace it. */
export class SeoTaskLoadGenerations {
  private generations = new Map<string, number>();

  begin(siteId: string) {
    const generation = (this.generations.get(siteId) ?? 0) + 1;
    this.generations.set(siteId, generation);
    return generation;
  }

  async mutate(siteId: string, write: () => Promise<unknown>) {
    this.begin(siteId);
    await write();
    // Reads started during the write may still have observed pre-commit state.
    return this.begin(siteId);
  }

  isCurrent(siteId: string, generation: number) {
    return this.generations.get(siteId) === generation;
  }
}
