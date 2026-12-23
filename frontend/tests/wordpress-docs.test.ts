import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('WordPress onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the plugin, its settings and Site Health with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'WordPress' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'wordpress');
    expect(card.textContent).toContain('Settings → Slimlytics');
    expect(card.textContent).toContain('write key');
    expect(card.textContent).toContain('Site Health');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/WORDPRESS.md'));
  });
});
