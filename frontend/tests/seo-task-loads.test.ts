import { describe, expect, it } from 'vitest';
import { SeoTaskLoadGenerations } from '../src/lib/seo-task-loads.ts';

describe('SeoTaskLoadGenerations', () => {
  it('invalidates a background read started while the server was still writing', async () => {
    const loads = new SeoTaskLoadGenerations();
    const write = loads.mutate('site', async () => undefined);
    const during = loads.begin('site');
    await write;
    expect(loads.isCurrent('site', during)).toBe(false);
  });

  it('rejects an older list response after a newer list load starts', () => {
    const loads = new SeoTaskLoadGenerations();
    const older = loads.begin('site-1');
    const newer = loads.begin('site-1');

    expect(loads.isCurrent('site-1', newer)).toBe(true);
    expect(loads.isCurrent('site-1', older)).toBe(false);
  });

  it('rejects a list response that overlapped a task mutation', () => {
    const loads = new SeoTaskLoadGenerations();
    const listBeforeMutation = loads.begin('site-1');
    const mutation = loads.begin('site-1');

    expect(loads.isCurrent('site-1', listBeforeMutation)).toBe(false);
    expect(loads.isCurrent('site-1', mutation)).toBe(true);
  });

  it('keeps generations separate for different sites', () => {
    const loads = new SeoTaskLoadGenerations();
    const firstSite = loads.begin('site-1');
    loads.begin('site-2');

    expect(loads.isCurrent('site-1', firstSite)).toBe(true);
  });
});
