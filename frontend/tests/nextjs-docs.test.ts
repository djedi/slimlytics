import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Next.js onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the Next.js setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Next.js' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'nextjs');
    expect(card.textContent).toContain('@slimlytics/tracker/nextjs');
    expect(card.textContent).toContain('NEXT_PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(card.textContent).toContain('<SlimlyticsAnalytics />');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET/);
  });
});
