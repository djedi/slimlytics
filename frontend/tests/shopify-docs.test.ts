import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Shopify onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the app embed, consent and the checkout limit with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Shopify' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'shopify');
    expect(card.textContent).toContain('App embeds');
    expect(card.textContent).toContain('write key');
    expect(card.textContent).toContain('Customer Privacy');
    expect(card.textContent).toMatch(/checkout/i);
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/SHOPIFY.md'));
  });
});
