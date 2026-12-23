import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import AiCrawlerChecker from '../src/lib/components/marketing/AiCrawlerChecker.svelte';
import CheckerPage from '../src/routes/(marketing)/tools/ai-crawler-checker/+page.svelte';
import MarketingFooter from '../src/lib/components/marketing/MarketingFooter.svelte';
import {
  AI_AGENTS,
  MAX_ROBOTS_BYTES,
  checkAiCrawlers,
  evaluate,
  normalizePath,
  parseRobots
} from '../src/lib/ai-crawler-policy';

const verdictFor = (robots: string, token: string, path = '/') =>
  checkAiCrawlers(robots, path).results.find(r => r.agent.token === token)!;

describe('robots.txt parsing', () => {
  it('groups consecutive user-agent lines and ignores comments and unknown directives', () => {
    const parsed = parseRobots('# hi\nUser-agent: GPTBot\nuser-agent: ClaudeBot # both\nDisallow: /a\nCrawl-delay: 5\nSitemap: https://example.com/s.xml\n');
    expect(parsed.groups).toHaveLength(1);
    expect(parsed.groups[0].agents).toEqual(['gptbot', 'claudebot']);
    expect(parsed.groups[0].rules).toEqual([{ allow: false, pattern: '/a', line: 4 }]);
    expect(parsed.issues).toEqual([]);
  });

  it('reports malformed lines, orphan rules and unknown directives without throwing', () => {
    const parsed = parseRobots('Disallow: /early\nUser-agent GPTBot\nUser-agent: *\nDisalow: /typo\nAllow: no-slash\n<html>');
    const messages = parsed.issues.map(i => `${i.line}:${i.message}`).join('\n');
    expect(messages).toMatch(/1:.*before any User-agent/);
    expect(messages).toMatch(/2:.*missing ":"/);
    expect(messages).toMatch(/4:.*Unknown directive "Disalow"/);
    expect(messages).toMatch(/5:.*should start with "\/"/);
    expect(messages).toMatch(/6:.*HTML/);
    expect(parsed.groups).toHaveLength(1);
  });

  it('accepts BOM, CRLF and an empty disallow', () => {
    const parsed = parseRobots('﻿User-agent: *\r\nDisallow:\r\n');
    expect(parsed.issues).toEqual([]);
    expect(evaluate(parsed, 'GPTBot', '/x').allowed).toBe(true);
  });

  it('rejects oversized input', () => {
    const result = checkAiCrawlers('#'.repeat(MAX_ROBOTS_BYTES + 1), '/');
    expect(result.error).toMatch(/too large/i);
    expect(result.results).toEqual([]);
  });
});

describe('group selection and precedence', () => {
  it('implicitly allows only the robots.txt URI even under a blanket ban', () => {
    const robots = 'User-agent: *\nDisallow: /\nDisallow: /robots.txt$';
    for (const path of ['/robots.txt', '/%72obots.txt']) {
      const result = verdictFor(robots, 'GPTBot', path);
      expect(result.status).toBe('allowed');
      expect(result.rule).toBeNull();
      expect(result.reason).toMatch(/implicitly allowed/i);
      expect(result.reason).not.toMatch(/restricts|no rule matches/i);
    }
    for (const path of ['/Robots.txt', '/robots.txt.bak', '/robots.txt?x=1']) {
      expect(verdictFor(robots, 'GPTBot', path).status).toBe('blocked');
    }
  });

  it.each(['User-agent GPTBot\nDisallow: /', 'User-agent: GPTBot\nDisallow /', '<html>', 'User-agent: GPTBot, ClaudeBot\nDisallow: /'])('avoids false certainty for %s', robots => {
    expect(verdictFor(robots, 'GPTBot').status).toBe('uncertain');
  });

  it('ignores extension records between agents', () => {
    expect(verdictFor('User-agent: GPTBot\nSitemap: https://example.org/map\nUser-agent: ClaudeBot\nDisallow: /', 'GPTBot').status).toBe('blocked');
  });

  it('compares equivalent encoded paths at equal specificity without decoding reserved slashes', () => {
    const robots = 'User-agent: *\nDisallow: /%61%C3%A9\nAllow: /aé\nDisallow: /%62\nDisallow: /a%2Fb';
    expect(verdictFor(robots, 'GPTBot', '/aé').rule?.allow).toBe(true);
    expect(verdictFor(robots, 'GPTBot', '/b').status).toBe('blocked');
    expect(verdictFor(robots, 'GPTBot', '/a/b').status).toBe('allowed');
  });
  it('prefers the specific group over * and merges repeated groups', () => {
    const robots = 'User-agent: *\nDisallow: /\n\nUser-agent: GPTBot\nAllow: /\n\nUser-agent: gptbot\nDisallow: /private\n';
    expect(verdictFor(robots, 'GPTBot', '/').status).toBe('allowed');
    expect(verdictFor(robots, 'GPTBot', '/private/x').status).toBe('blocked');
    const claude = verdictFor(robots, 'ClaudeBot', '/');
    expect(claude.status).toBe('blocked');
    expect(claude.group).toBe('*');
  });

  it('allows everything when nothing applies', () => {
    const robots = 'User-agent: Googlebot\nDisallow: /\n';
    const v = verdictFor(robots, 'CCBot');
    expect(v.status).toBe('allowed');
    expect(v.group).toBeNull();
    expect(v.reason).toMatch(/no group/i);
  });

  it('uses the longest match and lets Allow win ties', () => {
    const parsed = parseRobots('User-agent: *\nDisallow: /docs\nAllow: /docs/public\nAllow: /tie\nDisallow: /tie\n');
    expect(evaluate(parsed, 'x', '/docs/secret').allowed).toBe(false);
    expect(evaluate(parsed, 'x', '/docs/public/a').allowed).toBe(true);
    expect(evaluate(parsed, 'x', '/tie').allowed).toBe(true);
    expect(evaluate(parsed, 'x', '/docs/public/a').rule?.pattern).toBe('/docs/public');
  });

  it('does not treat a prefix of a different token as a match', () => {
    const robots = 'User-agent: Claude\nDisallow: /\n';
    expect(verdictFor(robots, 'ClaudeBot').status).toBe('allowed');
  });
});

describe('wildcards', () => {
  it.each(['GPTBot', 'Google-Extended'])('ignores redundant wildcards in specificity for %s', token => {
    const rules = 'User-agent: *\nDisallow: /private***\nAllow: /private\nAllow: /****************\nDisallow: /private/data';
    expect(verdictFor(rules, token, '/private/data').status).toBe('blocked');
    expect(verdictFor('User-agent: *\nDisallow: /private***\nAllow: /private', token, '/private').status).toBe('allowed');
    expect(verdictFor('User-agent: *\nDisallow: /a***b\nAllow: /a*b', token, '/axb').status).toBe('allowed');
    expect(verdictFor('User-agent: *\nDisallow: /a*$\nAllow: /a', token, '/abc').status).toBe('allowed');
    expect(verdictFor('User-agent: *\nDisallow: /a$*', token, '/a$bc').status).toBe('blocked');
  });

  const parsed = parseRobots('User-agent: *\nDisallow: /*.pdf$\nDisallow: /*?session=\nDisallow: /a*b*c\nAllow: /a$\n');
  it.each([
    ['/files/report.pdf', false],
    ['/files/report.pdf?x=1', true],
    ['/search?q=1&session=2', true],
    ['/search?session=2', false],
    ['/aXbYc/z', false],
    ['/acb', true],
    ['/a', true]
  ])('%s → allowed=%s', (path, allowed) => {
    expect(evaluate(parsed, 'GPTBot', path).allowed).toBe(allowed);
  });

  it('measures specificity by pattern length including wildcards', () => {
    const p = parseRobots('User-agent: *\nAllow: /*/page\nDisallow: /blog/\n');
    // "/*/page" (7) beats "/blog/" (6)
    expect(evaluate(p, 'x', '/blog/page').allowed).toBe(true);
  });

  it('matches percent-encoding case-insensitively and encodes unicode', () => {
    const p = parseRobots('User-agent: *\nDisallow: /caf%c3%a9\n');
    expect(evaluate(p, 'x', '/café').allowed).toBe(false);
    expect(evaluate(p, 'x', '/caf%C3%A9').allowed).toBe(false);
  });

  it('survives pathological patterns quickly', () => {
    const p = parseRobots(`User-agent: *\nDisallow: /${'*a'.repeat(200)}$\n`);
    const start = performance.now();
    expect(evaluate(p, 'x', '/' + 'a'.repeat(2000) + 'b').allowed).toBe(true);
    expect(performance.now() - start).toBeLessThan(500);
  });
});

describe('path input', () => {
  it.each(['//private/report', '///private/report?q=1'])('preserves leading slashes in %s', path => {
    const local = normalizePath(path);
    expect(local).toEqual(normalizePath(`https://example.invalid${path}`));
    expect(verdictFor('User-agent: *\nDisallow: //', 'GPTBot', local.path).status).toBe('blocked');
  });

  it('normalizes full URLs and bare paths, keeps the query and drops the fragment', () => {
    expect(normalizePath('https://example.com/a?b=1#c')).toEqual({ path: '/a?b=1' });
    expect(normalizePath('docs')).toEqual({ path: '/docs' });
    expect(normalizePath('')).toEqual({ path: '/' });
    expect(normalizePath('javascript:alert(1)').error).toBeTruthy();
  });
});

describe('AI agent verdicts', () => {
  it('covers major search and training agents with documented sources', () => {
    const tokens = AI_AGENTS.map(a => a.token);
    for (const t of ['GPTBot', 'OAI-SearchBot', 'ChatGPT-User', 'ClaudeBot', 'Claude-SearchBot', 'Google-Extended', 'PerplexityBot', 'Applebot-Extended', 'CCBot']) {
      expect(tokens).toContain(t);
    }
    for (const a of AI_AGENTS) {
      expect(a.source).toMatch(/^https:\/\//);
      expect(['training', 'search', 'user']).toContain(a.purpose);
    }
  });

  it('marks user-initiated fetchers as uncertain even when blocked', () => {
    const v = verdictFor('User-agent: ChatGPT-User\nDisallow: /\n', 'ChatGPT-User');
    expect(v.status).toBe('uncertain');
    expect(v.reason).toMatch(/blocked/i);
  });

  it('marks results uncertain when the applicable group has malformed lines', () => {
    const v = verdictFor('User-agent: GPTBot\nDisalow: /\n', 'GPTBot');
    expect(v.status).toBe('uncertain');
  });

  it('never promises citations, traffic or access in explanations', () => {
    const { results } = checkAiCrawlers('User-agent: *\nAllow: /\n', '/');
    const text = results.map(r => r.reason).join(' ');
    expect(text).not.toMatch(/will (be )?(cite|index|rank|appear|crawl)|guarantee/i);
  });
});

describe('AI crawler checker component', () => {
  beforeEach(() => cleanup());

  it('does not fetch pasted URLs or render pasted markup as HTML', async () => {
    const request = vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('Unexpected request'));
    try {
      const { container } = render(AiCrawlerChecker, { props: { initial: 'User-agent: *\nDisallow: /\n<img src=x>: /' } });
      await fireEvent.input(screen.getByLabelText(/Path to check/i), { target: { value: 'https://example.invalid/private' } });
      expect(screen.getByRole('table')).toBeInTheDocument();
      expect(container.querySelector('img')).toBeNull();
      expect(request).not.toHaveBeenCalled();
    } finally {
      request.mockRestore();
    }
  });

  it('shows a verdict table for pasted rules and resets', async () => {
    render(AiCrawlerChecker);
    await fireEvent.input(screen.getByLabelText(/robots\.txt rules/i), { target: { value: 'User-agent: GPTBot\nDisallow: /\n' } });
    const row = screen.getByRole('row', { name: /GPTBot/ });
    expect(row).toHaveTextContent(/Blocked/);
    expect(screen.getByRole('row', { name: /ClaudeBot/ })).toHaveTextContent(/Allowed/);
    await fireEvent.input(screen.getByLabelText(/Path to check/i), { target: { value: 'javascript:x' } });
    expect(screen.getByLabelText(/Path to check/i)).toHaveAttribute('aria-invalid', 'true');
    await fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    expect((screen.getByLabelText(/robots\.txt rules/i) as HTMLTextAreaElement).value).toBe('');
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('lists parse issues with line numbers', async () => {
    render(AiCrawlerChecker, { props: { initial: 'bad\n'.repeat(1000) } });
    expect(screen.getAllByRole('listitem').length).toBeLessThan(100);
    cleanup();
    render(AiCrawlerChecker, { props: { initial: 'User-agent GPTBot\n' } });
    expect(screen.getByRole('list', { name: /Problems/ })).toHaveTextContent(/Line 1/);
  });

  it('page explains limits and links to the tracker check', () => {
    render(CheckerPage);
    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(/AI crawler/i);
    expect(document.body.textContent).toMatch(/does not guarantee/i);
    expect(screen.getByRole('link', { name: /Start tracking free/ })).toHaveAttribute('href', '/register');
  });

  it('is linked from the footer', () => {
    render(MarketingFooter);
    expect(screen.getByRole('link', { name: 'Free AI crawler checker' })).toHaveAttribute('href', '/tools/ai-crawler-checker');
  });
});
