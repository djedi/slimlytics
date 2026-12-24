import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MarketingFooter from '../src/lib/components/marketing/MarketingFooter.svelte';
import MarketingHeader from '../src/lib/components/marketing/MarketingHeader.svelte';
import { canonicalUrl } from '../src/lib/canonical';
import { demoAttention, demoHandoff } from '../src/lib/marketing/demo-portfolio';
import { positioningPillars } from '../src/lib/marketing/features';
import { READ_ONLY_TOOLS, assertCredentialFree } from '../src/lib/mcpRecipes';
import DemoPage from '../src/routes/(marketing)/demo/+page.svelte';
import HomePage from '../src/routes/(marketing)/+page.svelte';

const env = vi.hoisted(() => ({ PUBLIC_API_BASE_URL: undefined, PUBLIC_DEMO_MODE: undefined as string | undefined }));
vi.mock('$app/env/public', () => env);

const root = resolve(__dirname, '../..');
const read = (path: string) => readFileSync(join(root, path), 'utf8');

afterEach(() => {
  cleanup();
  env.PUBLIC_DEMO_MODE = undefined;
  vi.unstubAllGlobals();
});

describe('homepage positioning', () => {
  it('leads with the headline, a setup CTA and the demo', () => {
    render(HomePage);
    expect(screen.getByRole('heading', { level: 1 })).toHaveAccessibleName(
      'Stop checking your analytics. Start acting on them.'
    );
    expect(screen.getAllByRole('link', { name: /start free in the cloud/i })[0]).toHaveAttribute('href', '/register');
    expect(screen.getAllByRole('link', { name: /try the demo/i })[0]).toHaveAttribute('href', '/demo');
  });

  it('explains portfolio decisions, privacy and agent workflows', () => {
    render(HomePage);
    const section = screen.getByRole('region', { name: /from numbers to decisions/i });
    expect(within(section).getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)).toEqual(
      positioningPillars.map((pillar) => pillar.title)
    );
    for (const pillar of positioningPillars)
      expect(within(section).getByRole('link', { name: pillar.linkLabel })).toHaveAttribute('href', pillar.href);
  });

  it('names every measured call to action once, with an identifier the collector accepts', async () => {
    const demo = render(DemoPage);
    expect(await screen.findAllByRole('button', { name: /^Hand to an agent/ })).toHaveLength(3);
    const handoffs = [...demo.container.querySelectorAll('button[data-slimlytics-cta]')];
    expect(handoffs).toHaveLength(3);
    demo.unmount();
    const labels = [HomePage, DemoPage].flatMap((page) => {
      const { container, unmount } = render(page);
      const found = [...container.querySelectorAll('[data-slimlytics-cta]')].map((element) => element.getAttribute('data-slimlytics-cta')!);
      unmount();
      return found;
    });
    expect(labels).toEqual(expect.arrayContaining(['home_hero_start', 'home_hero_demo', 'demo_start', 'demo_connect_agent']));
    labels.push(...handoffs.map((button) => button.getAttribute('data-slimlytics-cta')!));
    expect(new Set(labels).size).toBe(labels.length);
    for (const label of labels) expect(label).toMatch(/^[a-z0-9_-]{1,80}$/i);
  });
});

describe('only shipped capabilities', () => {
  it('backs every pillar with documentation that exists', () => {
    for (const pillar of positioningPillars) {
      expect(pillar.evidence.length, pillar.title).toBeGreaterThan(0);
      for (const path of pillar.evidence) expect(existsSync(join(root, path)), path).toBe(true);
    }
  });

  it('hands off only to read-only tools the backend serves', () => {
    const backend = readdirSync(join(root, 'backend/src'), { recursive: true, encoding: 'utf8' })
      .filter((path) => path.endsWith('.rs')).map((path) => read(`backend/src/${path}`)).join('\n');
    for (const finding of demoAttention(7, 'priority').findings) {
      const { tools, prompt } = demoHandoff(finding);
      expect(tools[0]).toBe('portfolio_attention');
      expect(tools).not.toContain('search_console_report'); // Requires optional integrations:read.
      for (const tool of tools) {
        expect(READ_ONLY_TOOLS).toContain(tool);
        expect(backend).toContain(`"${tool}"`);
        expect(prompt).toContain(tool);
      }
      expect(prompt).toMatch(/read only/i);
      expect(() => assertCredentialFree(prompt)).not.toThrow();
    }
  });

  it('uses finding titles and recommendations the backend really writes', () => {
    const backend = read('backend/src/attention.rs');
    for (const { recommendation, evidence, kind } of demoAttention(7, 'priority').findings) {
      const template = kind === 'deviceConversionDrop' ? recommendation.replace(String(evidence.device), '{device}') : recommendation;
      expect(backend).toContain(template);
    }
    for (const title of ['Organic visitors to {path} fell {}', 'New referral from {host}', '{} conversion rate fell {}'])
      expect(backend).toContain(title);
  });
});

describe('sample portfolio', () => {
  it.each([7, 14, 28] as const)('would cross the documented thresholds over %i days', (days) => {
    const report = demoAttention(days, 'priority');
    expect(report.days).toBe(days);
    expect(report.findings.map((finding) => finding.kind)).toEqual(['organicDecline', 'deviceConversionDrop', 'newReferral']);
    for (const { kind, evidence, link } of report.findings) {
      const e = evidence as Record<string, number>;
      expect(link.days).toBe(days);
      if (kind === 'organicDecline') {
        expect(e.previous).toBeGreaterThanOrEqual(20);
        expect(e.change).toBeLessThanOrEqual(-40);
        expect((e.previous - e.current) / Math.sqrt(e.previous + e.current)).toBeGreaterThanOrEqual(3);
      } else if (kind === 'deviceConversionDrop') {
        expect(Math.min(e.sessions, e.previousSessions)).toBeGreaterThanOrEqual(50);
        expect(e.previousConversions).toBeGreaterThanOrEqual(5);
        const pooled = (e.conversions + e.previousConversions) / (e.sessions + e.previousSessions);
        const error = Math.sqrt(pooled * (1 - pooled) * (1 / e.sessions + 1 / e.previousSessions));
        expect((e.previousRate - e.rate) / 100 / error).toBeGreaterThan(2.5);
        expect(1 - e.rate / e.previousRate).toBeGreaterThanOrEqual(0.4);
      } else expect(e.current).toBeGreaterThanOrEqual(10);
    }
  });

  it('ranks by opportunity when asked and names no real site', () => {
    const { findings } = demoAttention(7, 'opportunity');
    expect(findings.map((finding) => finding.opportunity)).toEqual([...findings.map((finding) => finding.opportunity)].sort((a, b) => b - a));
    expect(findings[1].kind).toBe('newReferral');
    for (const finding of findings) expect(finding.siteName).toMatch(/^Sample /);
    expect(JSON.stringify(findings)).not.toMatch(/https?:|@|visitorId|sessionId/);
  });
});

describe('demo page', () => {
  it('works without an account or a network request, and never links into the private dashboard', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const { container } = render(DemoPage);
    expect(screen.getByRole('heading', { level: 1 })).toBeInTheDocument();
    expect(screen.getAllByText(/sample data/i).length).toBeGreaterThan(0);
    expect(await screen.findByText(/^Organic visitors to/)).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
    expect(container.querySelector('a[href^="/app"]')).toBeNull();
    expect(screen.getByRole('link', { name: /start free in the cloud/i })).toHaveAttribute('href', '/register');
    expect(screen.getByRole('link', { name: /connect your agent/i })).toHaveAttribute('href', '/docs/mcp');
  });

  it('turns the chosen finding into an agent handoff and follows the period', async () => {
    render(DemoPage);
    const buttons = await screen.findAllByRole('button', { name: /^Hand to an agent/ });
    expect(buttons).toHaveLength(3);
    expect(buttons[0]).toHaveAttribute('aria-pressed', 'true');
    const handoff = screen.getByRole('region', { name: /agent handoff/i });
    expect(handoff).toHaveTextContent('content_decay');
    await fireEvent.click(buttons[1]);
    expect(buttons[1]).toHaveAttribute('aria-pressed', 'true');
    expect(buttons[0]).toHaveAttribute('aria-pressed', 'false');
    expect(handoff).toHaveTextContent('conversion_opportunities');
    expect(within(handoff).getByRole('status')).toHaveTextContent(/conversion rate fell/);
    await fireEvent.change(screen.getByLabelText('Attention period'), { target: { value: '28' } });
    await screen.findAllByRole('button', { name: /^Hand to an agent/ });
    expect(handoff).toHaveTextContent('last 28 days');
    expect(handoff).toHaveTextContent('conversion_opportunities');
  });

  it('offers the full demo dashboard only on demo deployments', () => {
    render(DemoPage);
    expect(screen.queryByRole('link', { name: /full demo dashboard/i })).toBeNull();
    cleanup();
    env.PUBLIC_DEMO_MODE = 'true';
    render(DemoPage);
    expect(screen.getByRole('link', { name: /full demo dashboard/i })).toHaveAttribute('href', '/login');
  });

  it('is discoverable', () => {
    render(MarketingHeader);
    expect(screen.getByRole('link', { name: 'Demo' })).toHaveAttribute('href', '/demo');
    cleanup();
    render(MarketingFooter);
    expect(screen.getByRole('link', { name: 'Demo' })).toHaveAttribute('href', '/demo');
    expect(canonicalUrl('https://example.test', '/demo')).toBe('https://example.test/demo');
    expect(read('frontend/static/sitemap.xml')).toContain('<loc>https://slimlytics.com/demo</loc>');
  });
});
