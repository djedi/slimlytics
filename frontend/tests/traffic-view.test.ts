import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import TrafficViewSwitch from '../src/lib/components/TrafficViewSwitch.svelte';
import { ApiClient } from '../src/lib/api';
import {
  TRAFFIC_VIEW_STORAGE_KEY,
  loadTrafficView,
  saveTrafficView,
  trafficQuery,
  type TrafficView
} from '../src/lib/traffic-view';

function memoryStorage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
    values
  };
}

describe('traffic view switch', () => {
  afterEach(cleanup);

  function setup(value: TrafficView = 'human') {
    const onchange = vi.fn();
    render(TrafficViewSwitch, { value, onchange });
    return onchange;
  }

  it('offers the three views in plain words under one group', () => {
    setup();
    expect(screen.getByRole('group', { name: 'Traffic shown' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'People' })).toBeChecked();
    expect(screen.getByRole('radio', { name: 'People + suspected bots' })).not.toBeChecked();
    expect(screen.getByRole('radio', { name: 'All traffic' })).not.toBeChecked();
  });

  it('marks the active view', () => {
    setup('all');
    expect(screen.getByRole('radio', { name: 'All traffic' })).toBeChecked();
    expect(screen.getByRole('radio', { name: 'People' })).not.toBeChecked();
  });

  it('reports a new choice straight away', async () => {
    const onchange = setup();
    await fireEvent.click(screen.getByRole('radio', { name: 'People + suspected bots' }));
    expect(onchange).toHaveBeenCalledWith('suspected');
  });
});

describe('traffic view persistence', () => {
  it('defaults to people when nothing or something unknown is saved', () => {
    expect(loadTrafficView(memoryStorage())).toBe('human');
    expect(loadTrafficView(memoryStorage({ [TRAFFIC_VIEW_STORAGE_KEY]: 'bots' }))).toBe('human');
    expect(loadTrafficView(undefined)).toBe('human');
  });

  it('remembers a wider view and forgets it when switching back to people', () => {
    const storage = memoryStorage();
    saveTrafficView('suspected', storage);
    expect(storage.values.get(TRAFFIC_VIEW_STORAGE_KEY)).toBe('suspected');
    expect(loadTrafficView(storage)).toBe('suspected');
    saveTrafficView('human', storage);
    expect(storage.values.has(TRAFFIC_VIEW_STORAGE_KEY)).toBe(false);
  });

  it('survives storage that throws', () => {
    const broken = {
      getItem: () => { throw new Error('blocked'); },
      setItem: () => { throw new Error('blocked'); },
      removeItem: () => { throw new Error('blocked'); }
    };
    expect(loadTrafficView(broken)).toBe('human');
    expect(() => saveTrafficView('all', broken)).not.toThrow();
  });
});

describe('traffic view requests', () => {
  it('leaves people-only request URLs unchanged and adds the view otherwise', async () => {
    expect(trafficQuery('human')).toBe('');
    expect(trafficQuery('all')).toBe('&traffic=all');
    const urls: string[] = [];
    const fetcher = vi.fn(async (url: RequestInfo | URL) => {
      urls.push(String(url));
      return new Response('[]', { status: 200, headers: { 'content-type': 'application/json' } });
    });
    const api = new ApiClient('/api', fetcher as unknown as typeof fetch);
    api.setToken('token');
    await api.report('site', 'pages', 7);
    await api.report('site', 'pages', 7, 'suspected');
    expect(urls[0]).not.toContain('traffic=');
    expect(urls[1]).toContain('&traffic=suspected');
  });
});
