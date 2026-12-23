import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Nuxt onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the Nuxt plugin setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Nuxt' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'nuxt');
    expect(card.textContent).toContain('@slimlytics/tracker/nuxt');
    expect(card.textContent).toContain('plugins/slimlytics.client.ts');
    expect(card.textContent).toContain('NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET|NEXT_PUBLIC/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/NUXT.md'));
  });
});
