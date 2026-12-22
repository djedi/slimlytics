/** Personal API keys for agents (MCP clients, scripts): read-only and site-limited by default. */

export type AgentScope =
  | 'sites:read'
  | 'sites:write'
  | 'analytics:read'
  | 'analytics:write'
  | 'integrations:read'
  | 'integrations:write';

export const SCOPE_LABELS: { scope: AgentScope; label: string; write: boolean }[] = [
  { scope: 'sites:read', label: 'Read site settings', write: false },
  { scope: 'analytics:read', label: 'Read analytics', write: false },
  { scope: 'integrations:read', label: 'Read Search Console and Bing data', write: false },
  { scope: 'sites:write', label: 'Change site settings', write: true },
  { scope: 'analytics:write', label: 'Change analytics settings', write: true },
  { scope: 'integrations:write', label: 'Change integrations', write: true }
];

export const READ_ONLY_SCOPES: AgentScope[] = ['sites:read', 'analytics:read'];

export interface AgentKey {
  id: string;
  name: string;
  tokenPrefix: string;
  scopes: string[];
  /** `null` for account-wide keys, including every key made before site selection existed. */
  siteIds: string[] | null;
  allSites: boolean;
  lastUsedAt?: string | null;
  expiresAt: string;
  createdAt: string;
}
export interface AgentKeyCreated extends AgentKey { token: string }

export interface AgentKeyInput {
  name: string;
  expiresInDays: number;
  scopes: AgentScope[];
  siteIds?: string[];
  allSites?: true;
}

export interface AgentKeyEvent {
  at: string;
  action: string;
  siteId: string | null;
  outcome: 'allowed' | 'denied' | 'success' | 'error';
  argumentKeys: string[];
}
export interface AgentKeyActivity {
  tokenId: string;
  name: string;
  revoked: boolean;
  revokedAt: string | null;
  events: AgentKeyEvent[];
}

export interface AgentKeyDraft {
  name: string;
  expiresInDays: number;
  scopes: AgentScope[];
  siteIds: string[];
  allSites: boolean;
}

export const emptyKeyDraft = (): AgentKeyDraft => ({
  name: '',
  expiresInDays: 90,
  scopes: [...READ_ONLY_SCOPES],
  siteIds: [],
  allSites: false
});

export function validateKeyDraft(draft: AgentKeyDraft): string | null {
  if (!draft.name.trim()) return 'Give the key a name.';
  if (!draft.scopes.length) return 'Choose at least one permission.';
  if (!draft.allSites && !draft.siteIds.length) return 'Choose at least one site, or allow all sites.';
  return null;
}

/** The request body: an explicit site list, or the explicit all-sites opt-in, never both. */
export function agentKeyInput(draft: AgentKeyDraft): AgentKeyInput {
  const base = { name: draft.name.trim(), expiresInDays: draft.expiresInDays, scopes: [...draft.scopes] };
  return draft.allSites ? { ...base, allSites: true } : { ...base, siteIds: [...new Set(draft.siteIds)] };
}

export function describeSites(key: AgentKey, sites: { id: string; name: string }[]): string {
  if (key.allSites || !key.siteIds) return 'All sites';
  const names = key.siteIds.map((id) => sites.find((site) => site.id === id)?.name).filter(Boolean) as string[];
  const missing = key.siteIds.length - names.length;
  if (missing) names.push(`${missing} site${missing === 1 ? '' : 's'} you no longer access`);
  return names.join(', ');
}

export function describeScopes(scopes: string[]): string {
  return scopes.some((scope) => scope.endsWith(':write')) ? 'Can make changes' : 'Read-only';
}

export const OUTCOME_LABELS: Record<AgentKeyEvent['outcome'], string> = {
  allowed: 'Allowed',
  success: 'Succeeded',
  denied: 'Denied',
  error: 'Failed'
};
