// Alert destinations: Slack, Discord, Telegram and signed webhooks. See docs/ALERTS.md.
// Credentials are write-only: the API returns a non-secret `target` hint and never the URL or
// bot token, and the UI clears them from the form as soon as they are saved.
import type { AlertKind } from './alerts';

export type DestinationKind = 'slack' | 'discord' | 'telegram' | 'webhook';
export type Transition = 'triggered' | 'recovered';

export interface DestinationDelivery {
  id: string;
  isTest: boolean;
  status: 'pending' | 'delivering' | 'delivered' | 'failed' | 'cancelled';
  attempts: number;
  lastError: string | null;
  title: string | null;
  nextAttemptAt: string;
  createdAt: string;
  deliveredAt: string | null;
}

export interface AlertDestination {
  id: string;
  kind: DestinationKind;
  name: string;
  /** A display hint with no secret, e.g. "hooks.slack.com". */
  target: string;
  status: 'active' | 'disabled' | 'revoked';
  siteIds: string[];
  kinds: AlertKind[];
  transitions: Transition[];
  consecutiveFailures: number;
  lastDeliveredAt: string | null;
  lastError: string | null;
  createdAt: string;
  revokedAt: string | null;
  recentDeliveries: DestinationDelivery[];
  /** Webhooks only, returned once on creation or rotation. */
  signingSecret?: string;
}

export interface DestinationList {
  destinations: AlertDestination[];
  limit: number;
}

export interface DestinationInput {
  kind?: DestinationKind;
  name?: string;
  enabled?: boolean;
  url?: string;
  botToken?: string;
  chatId?: string;
  siteIds?: string[];
  kinds?: AlertKind[];
  transitions?: Transition[];
}

export interface DestinationDraft {
  kind: DestinationKind;
  name: string;
  url: string;
  botToken: string;
  chatId: string;
  siteIds: string[];
  kinds: AlertKind[];
  transitions: Transition[];
}

export const DESTINATION_LABELS: Record<DestinationKind, string> = {
  slack: 'Slack',
  discord: 'Discord',
  telegram: 'Telegram',
  webhook: 'Webhook'
};

export const emptyDraft = (): DestinationDraft => ({
  kind: 'slack',
  name: '',
  url: '',
  botToken: '',
  chatId: '',
  siteIds: [],
  kinds: [],
  transitions: ['triggered', 'recovered']
});

function httpsUrl(value: string): URL | null {
  try {
    const url = new URL(value.trim());
    return url.protocol === 'https:' && !url.username && !url.password && !url.port && !url.hash ? url : null;
  } catch {
    return null;
  }
}

const TOKEN = /^[A-Za-z0-9_-]+$/;

/** Mirrors the server's checks so mistakes are caught before a credential is sent. */
export function validateDraft(draft: DestinationDraft): string {
  if (!draft.name.trim() || draft.name.trim().length > 80) return 'Give the destination a name (up to 80 characters).';
  if (!draft.transitions.length) return 'Choose at least one of alerts or recoveries.';
  switch (draft.kind) {
    case 'slack': {
      const url = httpsUrl(draft.url);
      const parts = url?.pathname.split('/').filter(Boolean) ?? [];
      const ok = url?.hostname === 'hooks.slack.com' && !url.search && ['services', 'triggers'].includes(parts[0]) && parts.length >= 3 && parts.slice(1).every((p) => TOKEN.test(p));
      return ok ? '' : 'Use a Slack incoming webhook URL (https://hooks.slack.com/services/…).';
    }
    case 'discord': {
      const url = httpsUrl(draft.url);
      const parts = url?.pathname.split('/').filter(Boolean) ?? [];
      const ok =
        !!url &&
        ['discord.com', 'discordapp.com', 'ptb.discord.com', 'canary.discord.com'].includes(url.hostname) &&
        !url.search &&
        parts.length === 4 &&
        parts[0] === 'api' &&
        parts[1] === 'webhooks' &&
        /^\d{1,24}$/.test(parts[2]) &&
        TOKEN.test(parts[3]) &&
        parts[3].length >= 20;
      return ok ? '' : 'Use a Discord webhook URL (https://discord.com/api/webhooks/…).';
    }
    case 'telegram':
      if (!/^\d{3,15}:[A-Za-z0-9_-]{30,128}$/.test(draft.botToken.trim())) return 'Paste the bot token from @BotFather (123456:ABC…).';
      if (!/^(-?\d{1,20}|@[A-Za-z][A-Za-z0-9_]{4,31})$/.test(draft.chatId.trim())) return 'Use a numeric chat id or an @channel name.';
      return '';
    case 'webhook': {
      const url = httpsUrl(draft.url);
      if (!url) return 'Webhook URLs must use https on port 443, without credentials.';
      return '';
    }
  }
}

/** The create request: only the credential fields the chosen service uses, trimmed. */
export function destinationInput(draft: DestinationDraft): DestinationInput {
  const input: DestinationInput = {
    kind: draft.kind,
    name: draft.name.trim(),
    siteIds: [...draft.siteIds],
    kinds: [...draft.kinds],
    transitions: [...draft.transitions]
  };
  if (draft.kind === 'telegram') {
    input.botToken = draft.botToken.trim();
    input.chatId = draft.chatId.trim();
  } else {
    input.url = draft.url.trim();
  }
  return input;
}

export function destinationStatus(d: AlertDestination): string {
  switch (d.status) {
    case 'revoked':
      return 'Revoked: its credential was erased';
    case 'disabled':
      return `Paused${d.lastError ? `: ${d.lastError}` : ''}`;
    default:
      return d.consecutiveFailures > 0 ? `Active · ${d.consecutiveFailures} recent failure${d.consecutiveFailures === 1 ? '' : 's'}` : 'Active';
  }
}

export function deliveryStatus(x: DestinationDelivery): string {
  const label = x.isTest ? 'Test ' : '';
  switch (x.status) {
    case 'delivered':
      return `${label}delivered`.replace(/^./, (c) => c.toUpperCase());
    case 'failed':
      return `${label}failed after ${x.attempts} attempt${x.attempts === 1 ? '' : 's'}${x.lastError ? `: ${x.lastError}` : ''}`.replace(/^./, (c) => c.toUpperCase());
    case 'cancelled':
      return `Cancelled${x.lastError ? `: ${x.lastError}` : ''}`;
    default:
      return x.attempts > 0 ? `Retrying (attempt ${x.attempts + 1})${x.lastError ? ` after: ${x.lastError}` : ''}` : 'Queued';
  }
}
