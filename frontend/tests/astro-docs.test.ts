import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Astro onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the Astro integration setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Astro' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'astro');
    expect(card.textContent).toContain('@slimlytics/tracker/astro');
    expect(card.textContent).toContain('astro.config.mjs');
    expect(card.textContent).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET|NEXT_PUBLIC/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/ASTRO.md'));
  });
});
