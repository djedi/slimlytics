import { readFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import McpDocs from '../src/lib/components/McpDocs.svelte';
import {
  READ_ONLY_TOOLS,
  WRITE_TOOLS,
  agentRecipes,
  assertCredentialFree,
  clientSetup,
  configDownloadHref,
  mcpServerUrl
} from '../src/lib/mcpRecipes';

const randomSecret = () => randomBytes(18).toString('base64url');
const skill = readFileSync(
  resolve(dirname(fileURLToPath(import.meta.url)), '../../skills/slimlytics/SKILL.md'),
  'utf8'
);

describe('MCP server URL validation', () => {
  it('builds the endpoint from an HTTPS or loopback origin', () => {
    expect(mcpServerUrl('https://slimlytics.com/')).toBe('https://slimlytics.com/api/mcp');
    expect(mcpServerUrl('http://localhost:8080')).toBe('http://localhost:8080/api/mcp');
  });

  it('rejects credentials, plain HTTP and extra URL parts', () => {
    const secret = randomSecret();
    expect(() => mcpServerUrl(`https://user:${secret}@analytics.example.com`)).toThrow(/credentials/);
    expect(() => mcpServerUrl(`https://analytics.example.com?token=${secret}`)).toThrow();
    expect(() => mcpServerUrl(`https://analytics.example.com/#${secret}`)).toThrow();
    expect(() => mcpServerUrl('http://analytics.example.com')).toThrow(/HTTPS/);
    expect(() => mcpServerUrl('javascript:alert(1)')).toThrow();
    expect(() => mcpServerUrl('not a url')).toThrow();
  });
});

describe('credential guard', () => {
  it('rejects bearer tokens, Slimlytics keys and secret-looking parameters', () => {
    const secret = randomSecret();
    expect(() => assertCredentialFree(`Authorization: Bearer ${secret}`)).toThrow();
    expect(() => assertCredentialFree(`key slyt_${secret}`)).toThrow();
    expect(() => assertCredentialFree(`https://x.example/?access_token=${secret}`)).toThrow();
    expect(() => assertCredentialFree(`password: ${secret}`)).toThrow();
  });

  it('allows environment-variable references and plain configuration', () => {
    expect(() => assertCredentialFree('--header "Authorization: Bearer $SLIMLYTICS_TOKEN"')).not.toThrow();
    expect(() => assertCredentialFree('{"type":"http","url":"https://slimlytics.com/api/mcp"}')).not.toThrow();
  });
});

describe('client setup and safe configuration links', () => {
  const setup = clientSetup('https://slimlytics.com');

  it('produces validated OAuth setup for Claude Code, Codex and Hermes', () => {
    expect(setup.claude.command).toBe(
      'claude mcp add --transport http slimlytics https://slimlytics.com/api/mcp'
    );
    expect(JSON.parse(setup.claude.projectJson).mcpServers.slimlytics).toEqual({
      type: 'http',
      url: 'https://slimlytics.com/api/mcp'
    });
    expect(setup.codex.command).toContain('codex mcp add slimlytics --url https://slimlytics.com/api/mcp');
    expect(setup.codex.toml).toContain('url = "https://slimlytics.com/api/mcp"');
    expect(setup.hermes.yaml).toContain('auth: oauth');
    for (const text of [setup.claude.command, setup.claude.projectJson, setup.codex.toml, setup.hermes.yaml]) {
      expect(() => assertCredentialFree(text)).not.toThrow();
    }
  });

  it('pre-approves only read-only tools', () => {
    for (const tool of new Set(agentRecipes.flatMap(recipe => recipe.tools))) {
      expect(setup.codex.toml).toContain(`"${tool}"`);
      expect(setup.hermes.readOnlyYaml).toContain(tool);
      expect(JSON.parse(setup.claude.settingsJson).permissions.allow).toContain(`mcp__slimlytics__${tool}`);
    }
    const allow: string[] = JSON.parse(setup.claude.settingsJson).permissions.allow;
    expect(allow.length).toBeGreaterThan(0);
    for (const rule of allow) expect(READ_ONLY_TOOLS).toContain(rule.replace('mcp__slimlytics__', ''));
    for (const tool of WRITE_TOOLS) expect(setup.hermes.readOnlyYaml).not.toContain(tool);
    expect(JSON.parse(setup.claude.settingsJson).permissions.deny).toEqual(
      WRITE_TOOLS.map((tool) => `mcp__slimlytics__${tool}`)
    );
  });

  it('encodes configuration links locally and refuses secrets', () => {
    const href = configDownloadHref(setup.claude.projectJson, 'application/json');
    expect(href.startsWith('data:application/json;charset=utf-8,')).toBe(true);
    expect(decodeURIComponent(href.split(',').slice(1).join(','))).toBe(setup.claude.projectJson);
    const leaked = setup.claude.projectJson.replace('"http"', `"http", "headers": {"Authorization": "Bearer ${randomSecret()}"}`);
    expect(() => configDownloadHref(leaked, 'application/json')).toThrow();
    expect(() => configDownloadHref(JSON.stringify({token: randomSecret()}), 'application/json')).toThrow();
  });
});

describe('agent workflow recipes', () => {
  it('covers weekly audits, content decay, revenue opportunities and issue drafts', () => {
    expect(agentRecipes.map((recipe) => recipe.id)).toEqual([
      'weekly-audit',
      'content-decay',
      'revenue-opportunities',
      'issue-drafts'
    ]);
  });

  it('uses only read-only tools and never creates issues by default', () => {
    for (const recipe of agentRecipes) {
      expect(recipe.tools.length).toBeGreaterThan(0);
      for (const tool of recipe.tools) expect(READ_ONLY_TOOLS).toContain(tool);
      expect(recipe.prompt).not.toMatch(/gh issue create|create (an|the) issue(?! only)/i);
      expect(() => assertCredentialFree(recipe.prompt)).not.toThrow();
    }
    const drafts = agentRecipes.find((recipe) => recipe.id === 'issue-drafts')!;
    expect(drafts.prompt).toMatch(/do not (create|open|file)/i);
    expect(drafts.prompt).toMatch(/markdown/i);
  });
});

describe('installable skill', () => {
  it('has valid frontmatter and documents every recipe', () => {
    const match = skill.match(/^---\nname: slimlytics\ndescription: (.+)\n---\n/);
    expect(match).not.toBeNull();
    expect(match![1].length).toBeLessThanOrEqual(1024);
    for (const recipe of agentRecipes) {
      expect(skill).toContain(`## ${recipe.title}`);
      for (const tool of recipe.tools) expect(skill).toContain(tool);
    }
  });

  it('contains no credentials and forbids creating issues by default', () => {
    expect(() => assertCredentialFree(skill)).not.toThrow();
    expect(skill).toMatch(/never create(s)? issues/i);
    expect(skill).not.toMatch(/gh issue create/);
  });
});

describe('MCP docs page recipes', () => {
  afterEach(cleanup);

  it('shows skill installation, config downloads and workflow recipes', () => {
    render(McpDocs);
    expect(screen.getByRole('heading', { name: 'Install the Slimlytics skill' })).toBeInTheDocument();
    expect(document.body).toHaveTextContent('~/.claude/skills/slimlytics');
    expect(document.body).toHaveTextContent('~/.agents/skills/slimlytics');
    expect(document.body).toHaveTextContent('~/.hermes/skills/slimlytics');
    const download = screen.getByRole('link', { name: 'Download .mcp.json' });
    expect(download.getAttribute('href')).toMatch(/^data:application\/json/);
    expect(download).toHaveAttribute('download', '.mcp.json');
    expect(screen.getByRole('heading', { name: 'Agent workflow recipes' })).toBeInTheDocument();
    for (const recipe of agentRecipes) {
      expect(screen.getByRole('heading', { name: recipe.title })).toBeInTheDocument();
    }
    expect(document.body).toHaveTextContent(/never creates issues/i);
  });

  it('keeps credentials out of every link on the page', () => {
    render(McpDocs);
    for (const link of document.querySelectorAll('a[href]')) {
      const href = link.getAttribute('href')!;
      expect(() => assertCredentialFree(decodeURIComponent(href))).not.toThrow();
      if (/^https?:/.test(href)) expect(new URL(href).username).toBe('');
    }
  });
});
