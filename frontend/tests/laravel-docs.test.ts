import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Laravel onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the Blade partial and Vite entry setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Laravel' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'laravel');
    expect(card.textContent).toContain('@slimlytics/tracker/laravel');
    expect(card.textContent).toContain('resources/js/app.js');
    expect(card.textContent).toContain('SLIMLYTICS_WRITE_KEY');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET|VITE_/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/LARAVEL.md'));
  });
});
