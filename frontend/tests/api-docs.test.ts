import { render, screen, waitFor } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ApiDocs from '../src/lib/components/ApiDocs.svelte';

const createApiReference = vi.fn();
vi.mock('@scalar/api-reference', () => ({ createApiReference }));

describe('ApiDocs', () => {
  beforeEach(() => createApiReference.mockClear());

  it('offers API evaluators a clear first step before loading the reference', async () => {
    const { container } = render(ApiDocs);
    expect(screen.getByRole('heading', { name: 'Build with the Slimlytics API' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Create an account' })).toHaveAttribute('href', '/register');
    expect(screen.getByRole('link', { name: 'Read setup documentation' })).toHaveAttribute('href', '/docs');
    expect(container.querySelector('#scalar-api-reference')).toBeInTheDocument();
    await waitFor(() => expect(createApiReference).toHaveBeenCalledOnce());
    expect(createApiReference).toHaveBeenCalledWith(
      '#scalar-api-reference',
      expect.objectContaining({
        url: '/api/openapi.json',
        telemetry: false,
        withDefaultFonts: false
      })
    );
  });
});
