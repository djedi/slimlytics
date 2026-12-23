import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('Django onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the app, settings and template tag with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'Django' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'django');
    expect(card.textContent).toContain('slimlytics_django');
    expect(card.textContent).toContain('{% slimlytics %}');
    expect(card.textContent).toContain('WRITE_KEY');
    expect(card.textContent).toContain('manage.py check');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/DJANGO.md'));
  });
});
