import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import UtmBuilder from '../src/lib/components/marketing/UtmBuilder.svelte';
import UtmPage from '../src/routes/(marketing)/tools/utm-builder/+page.svelte';
import ComparisonPage from '../src/routes/(marketing)/tools/privacy-analytics-comparison/+page.svelte';
import MarketingFooter from '../src/lib/components/marketing/MarketingFooter.svelte';
import { buildCampaignUrl } from '../src/lib/utm-builder';
import { comparison, comparisonAgeDays } from '../src/lib/privacy-comparison';

const random = () => crypto.randomUUID().replace(/-/g, '');

describe('campaign URL builder', () => {
  it('encodes UTM values and keeps safe existing parameters and the fragment', () => {
    const result = buildCampaignUrl({
      url: 'https://example.com/pricing?plan=pro&utm_source=old#faq',
      source: 'news letter', medium: 'email', campaign: 'Winter & Sale', term: '', content: 'hero/cta'
    });
    expect(result.errors).toEqual([]);
    expect(result.url).toBe('https://example.com/pricing?plan=pro&utm_source=news+letter&utm_medium=email&utm_campaign=Winter+%26+Sale&utm_content=hero%2Fcta#faq');
    expect(result.warnings.join(' ')).toMatch(/replaced.*utm_source/i);
    expect(result.warnings.join(' ')).toMatch(/lowercase/i);
  });

  it('adds https to bare domains', () => {
    expect(buildCampaignUrl({ url: 'example.com', source: 'x', medium: 'y', campaign: 'z' }).url)
      .toBe('https://example.com/?utm_source=x&utm_medium=y&utm_campaign=z');
  });

  it('strips credentials-bearing query parameters and never builds URLs with logins', () => {
    const secret = random();
    const stripped = buildCampaignUrl({ url: `https://example.com/?token=${secret}&Email=a%40b.test&ref=ok`, source: 's', medium: 'm', campaign: 'c' });
    expect(stripped.url).not.toContain(secret);
    expect(stripped.url).not.toMatch(/email/i);
    expect(stripped.url).toContain('ref=ok');
    expect(stripped.removed).toEqual(['token', 'Email']);
    const login = buildCampaignUrl({ url: `https://user:${secret}@example.com/`, source: 's', medium: 'm', campaign: 'c' });
    expect(login.url).toBe('');
    expect(login.errors.map(e => e.message).join(' ')).toMatch(/username or password/i);
  });

  it('rejects unsafe or incomplete input', () => {
    for (const url of ['javascript:alert(1)', 'ftp://example.com', 'data:text/html,hi', '', 'https://']) {
      const result = buildCampaignUrl({ url, source: 's', medium: 'm', campaign: 'c' });
      expect(result.url, url).toBe('');
      expect(result.errors.length, url).toBeGreaterThan(0);
    }
    const missing = buildCampaignUrl({ url: 'https://example.com', source: ' ', medium: '', campaign: 'c' });
    expect(missing.errors.map(e => e.field)).toEqual(['source', 'medium']);
    expect(buildCampaignUrl({ url: 'https://example.com', source: 'x'.repeat(201), medium: 'm', campaign: 'c' }).errors[0].field).toBe('source');
  });


});

describe('UTM builder component', () => {
  beforeEach(() => cleanup());

  it('previews, copies and resets', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    render(UtmBuilder, { props: { clipboard: { writeText } } });
    await fireEvent.input(screen.getByLabelText(/Website URL/), { target: { value: 'example.com/landing' } });
    await fireEvent.input(screen.getByLabelText(/Campaign source/), { target: { value: 'newsletter' } });
    await fireEvent.input(screen.getByLabelText(/Campaign medium/), { target: { value: 'email' } });
    await fireEvent.input(screen.getByLabelText(/Campaign name/), { target: { value: 'spring' } });
    const preview = screen.getByLabelText('Campaign URL preview');
    expect(preview.textContent).toBe('https://example.com/landing?utm_source=newsletter&utm_medium=email&utm_campaign=spring');
    await fireEvent.click(screen.getByRole('button', { name: 'Copy URL' }));
    expect(writeText).toHaveBeenCalledWith(preview.textContent);
    expect(await screen.findByRole('status')).toHaveTextContent(/Copied/);
    expect(document.querySelector('a[href*="newsletter"]')).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    expect((screen.getByLabelText(/Website URL/) as HTMLInputElement).value).toBe('');
    expect(screen.queryByLabelText('Campaign URL preview')).toBeNull();
  });

  it('shows field errors accessibly and disables copy', async () => {
    render(UtmBuilder, { props: { initial: { url: 'javascript:alert(1)', source: 's', medium: 'm', campaign: 'c' } } });
    const url = screen.getByLabelText(/Website URL/);
    expect(url).toHaveAttribute('aria-invalid', 'true');
    expect(url.getAttribute('aria-describedby')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Copy URL' })).toBeDisabled();
  });

  it('blocks OAuth fragments and strips repeated private keys', () => {
    const build = (url: string) => buildCampaignUrl({ url, source: 's', medium: 'm', campaign: 'c' });
    expect(build('example.com/#access_token=test').url).toBe('');
    expect(build('example.com/?refresh_token=test&%54oken=test&ref=a&ref=b').url).toBe('https://example.com/?ref=a&ref=b&utm_source=s&utm_medium=m&utm_campaign=c');
  });

  it('reports clipboard failures', async () => {
    render(UtmBuilder, { props: { initial: { url: 'https://example.com', source: 's', medium: 'm', campaign: 'c' }, clipboard: { writeText: () => Promise.reject(new Error('denied')) } } });
    await fireEvent.click(screen.getByRole('button', { name: 'Copy URL' }));
    expect(await screen.findByRole('status')).toHaveTextContent(/select the URL/i);
  });
});

describe('tool pages', () => {
  beforeEach(() => cleanup());

  it('UTM page links to onboarding and campaign docs', () => {
    render(UtmPage);
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(/UTM/);
    expect(screen.getByRole('link', { name: /Start tracking free/ })).toHaveAttribute('href', '/register');
    expect(screen.getByRole('link', { name: /Install the tracker/ })).toHaveAttribute('href', '/docs#tracking-setup');
  });

  it('comparison is dated, sourced and explains every criterion', () => {
    const { container } = render(ComparisonPage);
    expect(container.querySelector(`time[datetime="${comparison.checkedOn}"]`)).not.toBeNull();
    expect(screen.getByRole('table')).toBeInTheDocument();
    for (const criterion of comparison.criteria) expect(container.textContent).toContain(criterion.definition);
    for (const product of comparison.products) {
      for (const criterion of comparison.criteria) {
        const cell = product.values[criterion.id];
        expect(cell, `${product.name} ${criterion.id}`).toBeDefined();
        expect(cell.source).toMatch(/^https:\/\//);
      }
    }
    expect(screen.getByRole('link', { name: /Build a campaign URL/ })).toHaveAttribute('href', '/tools/utm-builder');
  });

  it('flags the comparison as stale after six months', () => {
    expect(comparisonAgeDays(new Date(comparison.checkedOn + 'T00:00:00Z'))).toBe(0);
    expect(comparisonAgeDays(new Date(Date.parse(comparison.checkedOn) + 200 * 864e5))).toBe(200);
  });

  it('are linked from the footer', () => {
    render(MarketingFooter);
    expect(screen.getByRole('link', { name: 'Free UTM builder' })).toHaveAttribute('href', '/tools/utm-builder');
    expect(screen.getByRole('link', { name: 'Privacy analytics comparison' })).toHaveAttribute('href', '/tools/privacy-analytics-comparison');
  });
});
