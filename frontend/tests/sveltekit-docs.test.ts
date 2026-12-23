import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('SvelteKit onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the SvelteKit setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'SvelteKit' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'sveltekit');
    expect(card.textContent).toContain('@slimlytics/tracker/sveltekit');
    expect(card.textContent).toContain('PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(card.textContent).toContain('afterNavigate');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET|NEXT_PUBLIC/);
  });
});
