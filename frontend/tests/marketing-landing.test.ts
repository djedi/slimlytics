import { cleanup, render, screen } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../src/routes/(marketing)/+page.svelte';

vi.mock('$app/env/public', () => ({ PUBLIC_API_BASE_URL: undefined, PUBLIC_DEMO_MODE: undefined }));

const values = new Map<string, string>();
vi.stubGlobal('localStorage', {
  getItem: (key: string) => values.get(key) ?? null,
  setItem: (key: string, value: string) => values.set(key, value),
  removeItem: (key: string) => values.delete(key),
  clear: () => values.clear()
});

describe('marketing landing page', () => {
  beforeEach(() => {
    cleanup();
    values.clear();
  });

  it('renders the hero pitch and primary signup CTA', () => {
    render(Page);

    expect(screen.getByRole('heading', { level: 1, name: 'Stop checking your analytics. Start acting on them.' })).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: /start free in the cloud/i })[0]).toHaveAttribute(
      'href',
      '/register'
    );
    expect(screen.getAllByRole('link', { name: /self-hosting guide/i })[0]).toHaveAttribute('href', '/docs#self-hosting');
  });

  it('labels the sample findings as sample data', () => {
    render(Page);
    const preview = screen.getByRole('complementary', { name: 'Sample findings' });
    expect(preview).toHaveTextContent('Sample data');
    expect(preview.querySelectorAll('li')).toHaveLength(3);
    expect(preview).not.toHaveTextContent('online now');
  });

  it('surfaces product features and privacy highlights', () => {
    render(Page);

    expect(screen.getByRole('heading', { name: /cookieless by default/i })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /real-time spy/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /read the privacy model/i })).toHaveAttribute(
      'href',
      '/privacy'
    );
  });

  it('teases pricing plans on the homepage', () => {
    render(Page);
    expect(screen.getByText('Self-hosted')).toBeInTheDocument();
    expect(screen.getByText('Free')).toBeInTheDocument();
    expect(screen.getByText('Pro')).toBeInTheDocument();
    expect(screen.getByText('Business')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /compare plans in detail/i })).toHaveAttribute(
      'href',
      '/pricing'
    );
  });

  it('embeds the 30-second tour without downloading it until played', () => {
    render(Page);
    expect(screen.getByRole('heading', { name: 'Slimlytics in 30 seconds' })).toBeInTheDocument();
    const video = document.querySelector('video[data-tour-video]') as HTMLVideoElement;
    expect(video).toHaveAttribute('preload', 'none');
    expect(video).toHaveAttribute('poster', '/video/slimlytics-promo-poster.jpg');
    expect(video.querySelector('source')).toHaveAttribute('src', '/video/slimlytics-promo.mp4');
    expect(video).toHaveAccessibleDescription(/open source, run it your way/i);
    expect(document.querySelector('[data-tour-play]')).toHaveAttribute('hidden');
    expect(screen.getByRole('link', { name: /see the 30-second tour/i })).toHaveAttribute('href', '#tour');
  });

  it('links the install step to the tracking setup guide', () => {
    render(Page);
    expect(screen.getByRole('link', { name: /read the tracking setup guide/i })).toHaveAttribute('href', '/docs#tracking-setup');
  });

  it('links the first-party install claim to the tracking setup guide', () => {
    render(Page);
    expect(screen.getByRole('link', { name: /1 tag first-party script install/i })).toHaveAttribute(
      'href',
      '/docs#tracking-setup'
    );
  });
});
