import { readFileSync } from 'node:fs';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goto } from '$app/navigation';
import { trackActivation } from '../src/lib/activation';
import AuthForm from '../src/lib/components/AuthForm.svelte';
import Dashboard from '../src/routes/app/[[site]]/[[view]]/+page.svelte';

vi.mock('$app/env/public', () => ({ PUBLIC_API_BASE_URL: '/api', PUBLIC_DEMO_MODE: undefined }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(() => Promise.resolve()), replaceState: vi.fn() }));
vi.mock('$app/state', () => ({ page: { params: {}, url: new URL('https://fixture.test/app') } }));

const event = vi.fn();
const token = () => `${crypto.randomUUID()}.${btoa(JSON.stringify({ sub: crypto.randomUUID() }))}.${crypto.randomUUID()}`;

beforeEach(() => vi.stubGlobal('Slimlytics', { event }));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  localStorage.clear();
});

describe('trackActivation', () => {
  it('sends only the event name', () => {
    trackActivation('signup');
    expect(event.mock.calls).toEqual([['signup']]);
  });

  it('never breaks the product when the tracker is blocked or fails', () => {
    event.mockImplementationOnce(() => { throw new Error('tracker failure'); });
    expect(() => trackActivation('signup')).not.toThrow();
    vi.stubGlobal('Slimlytics', undefined);
    expect(() => trackActivation('signup')).not.toThrow();
  });
});

describe('signup', () => {
  async function submit(mode: 'login' | 'register', status: number) {
    const email = `${crypto.randomUUID()}@example.test`;
    const password = crypto.randomUUID();
    vi.stubGlobal('fetch', async () => status === 200
      ? Response.json({ accessToken: token(), user: { id: crypto.randomUUID(), email } })
      : Response.json({ error: 'conflict', message: 'Could not register.' }, { status }));
    render(AuthForm, { mode });
    if (mode === 'register') await fireEvent.input(screen.getByLabelText('Full name'), { target: { value: 'Fixture' } });
    await fireEvent.input(screen.getByLabelText('Email address'), { target: { value: email } });
    await fireEvent.input(screen.getByLabelText('Password'), { target: { value: password } });
    await fireEvent.submit(document.querySelector('form')!);
    return { email, password };
  }

  it('is recorded once, before leaving /register, without account details', async () => {
    const { email, password } = await submit('register', 200);
    await waitFor(() => expect(goto).toHaveBeenCalledWith('/app'));
    expect(event.mock.calls).toEqual([['signup']]);
    expect(event.mock.invocationCallOrder[0]).toBeLessThan(vi.mocked(goto).mock.invocationCallOrder[0]);
    expect(JSON.stringify(event.mock.calls)).not.toContain(email);
    expect(JSON.stringify(event.mock.calls)).not.toContain(password);
  });

  it('is not recorded for a failed registration or a sign-in', async () => {
    await submit('register', 409);
    await screen.findByRole('alert');
    expect(event).not.toHaveBeenCalled();
    cleanup();
    await submit('login', 200);
    await waitFor(() => expect(goto).toHaveBeenCalledWith('/app'));
    expect(event).not.toHaveBeenCalled();
  });
});

describe('first site', () => {
  async function addSite(existing: number, createStatus = 200) {
    localStorage.setItem('slimlytics_token', token());
    const wire = (name: string) => ({ id: crypto.randomUUID(), name, domain: `${name}.example.test`, timezone: 'UTC', writeKey: crypto.randomUUID(), allowedOrigins: [], retentionDays: 365 });
    const sites = Array.from({ length: existing }, (_, index) => wire(`existing-${index}`));
    vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
      if (url.endsWith('/sites')) {
        if (init.method !== 'POST') return Response.json(sites);
        return createStatus === 200 ? Response.json(wire('new')) : Response.json({ error: 'conflict', message: 'Domain already used.' }, { status: createStatus });
      }
      if (url.endsWith('/portfolio')) return Response.json({ favorites: [], groups: [] });
      if (url.endsWith('/me')) return Response.json({ id: crypto.randomUUID(), email: 'fixture@example.test' });
      if (url.includes('/overview')) {
        const none = { current: 0, previous: 0 };
        return Response.json({ views: none, visitors: none, sessions: none, events: none, trend: [] });
      }
      return Response.json([]);
    });
    render(Dashboard);
    await fireEvent.click((await screen.findAllByRole('button', { name: /add (your first )?site/i }))[0]);
    await fireEvent.input(await screen.findByLabelText(/site name|^name/i), { target: { value: 'Fixture' } });
    await fireEvent.input(screen.getByLabelText(/domain/i), { target: { value: 'new.example.test' } });
    await fireEvent.submit(screen.getByLabelText(/domain/i).closest('form')!);
  }

  it('is recorded when the workspace was empty, before the private site URL opens', async () => {
    await addSite(0);
    await waitFor(() => expect(goto).toHaveBeenCalled());
    expect(event.mock.calls).toEqual([['first_site_added']]);
    expect(event.mock.invocationCallOrder[0]).toBeLessThan(vi.mocked(goto).mock.invocationCallOrder[0]);
  });

  it('is not recorded for later sites or a rejected domain', async () => {
    await addSite(1);
    await waitFor(() => expect(goto).toHaveBeenCalled());
    expect(event).not.toHaveBeenCalled();
    cleanup();
    await addSite(0, 409);
    await screen.findByText(/Domain already used/);
    expect(event).not.toHaveBeenCalled();
  });
});

describe('first-party tracker', () => {
  const html = readFileSync('src/app.html', 'utf8');
  const boot = html.match(/<!-- Slimlytics first-party tracker[^]*?<script>([^]*?)<\/script>/)![1];
  const load = (pathname: string) => {
    const added: HTMLScriptElement[] = [];
    new Function('location', 'document', boot)({ pathname }, {
      createElement: () => document.createElement('script'),
      head: { appendChild: (script: HTMLScriptElement) => added.push(script) }
    });
    return added;
  };

  it('opts in to named calls to action only', () => {
    expect(load('/').map((script) => script.dataset.autoEvents)).toEqual(['cta']);
  });

  it('still never loads on shared links', () => {
    expect(load(`/share/${crypto.randomUUID()}`)).toEqual([]);
    expect(load(`/embed/${crypto.randomUUID()}`)).toEqual([]);
  });
});
