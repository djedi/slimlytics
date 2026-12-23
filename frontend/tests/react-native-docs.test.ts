import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import DocsHub from '../src/routes/docs/+page.svelte';

describe('React Native onboarding on the documentation hub', () => {
  afterEach(cleanup);

  it('shows the app setup with only the public write key', () => {
    render(DocsHub);
    const card = screen.getByRole('heading', { name: 'React Native' }).closest('article')!;
    expect(card).toHaveAttribute('id', 'react-native');
    expect(card.textContent).toContain('@slimlytics/tracker/react-native');
    expect(card.textContent).toContain('NavigationContainer');
    expect(card.textContent).toContain('appOrigin');
    expect(card.textContent).toMatch(/never.*API token/i);
    expect(card.textContent).not.toMatch(/slyt_|SECRET/);
    expect(card.querySelector('a')).toHaveAttribute('href', expect.stringContaining('docs/REACT_NATIVE.md'));
  });
});
