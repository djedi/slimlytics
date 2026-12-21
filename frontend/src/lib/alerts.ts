// Alert rules (opt-in, per user and site) and the notification queue. See docs/ALERTS.md.

export type AlertKind =
  | 'trafficSpike'
  | 'trafficDrop'
  | 'staleTracking'
  | 'firstVisitor'
  | 'firstConversion'
  | 'revenueMilestone'
  | 'botSpike'
  | 'rankingDrop'
  | 'googleAuthFailure'
  | 'bingAuthFailure'
  | 'newReferrer'
  | 'notFoundSpike';
export type AlertUnit = 'percent' | 'hours' | 'amount' | 'positions' | 'visitors' | 'none';
export type AlertChannel = 'inApp' | 'webhook';

export interface AlertRuleState {
  status: 'ok' | 'firing';
  availability: 'available' | 'unavailable';
  lastValue: number | null;
  lastTriggeredAt: string | null;
  lastRecoveredAt: string | null;
  lastEvaluatedAt: string | null;
}

export interface AlertRule {
  id?: string;
  kind: AlertKind;
  label: string;
  unit: AlertUnit;
  enabled: boolean;
  threshold: number;
  cooldownMinutes: number;
  channel: AlertChannel;
  webhookUrl: string | null;
  state: AlertRuleState | null;
  /** Only returned when a webhook rule is saved. */
  signingSecret?: string;
}

export interface AlertRuleList {
  siteId: string;
  canUseWebhook: boolean;
  rules: AlertRule[];
}

export interface AlertRuleInput {
  enabled: boolean;
  threshold: number;
  cooldownMinutes: number;
  channel: AlertChannel;
  webhookUrl?: string;
}

export interface AlertNotification {
  id: string;
  siteId: string;
  siteName: string;
  kind: AlertKind;
  transition: 'triggered' | 'recovered';
  channel: AlertChannel;
  title: string;
  status: 'pending' | 'delivering' | 'delivered' | 'failed' | 'cancelled';
  attempts: number;
  lastError: string | null;
  nextAttemptAt: string;
  createdAt: string;
  deliveredAt: string | null;
  readAt: string | null;
}

export interface NotificationList {
  notifications: AlertNotification[];
  unread: number;
}

const UNIT_SUFFIX: Record<AlertUnit, string> = {
  percent: '%',
  hours: ' hours',
  amount: '',
  positions: ' positions',
  visitors: ' visitors',
  none: ''
};

export function describeThreshold(rule: Pick<AlertRule, 'unit' | 'threshold'>): string {
  if (rule.unit === 'none') return '';
  return `${rule.threshold}${UNIT_SUFFIX[rule.unit]}`;
}

export function notificationStatus(n: AlertNotification): string {
  switch (n.status) {
    case 'delivered':
      return 'Delivered';
    case 'failed':
      return `Failed after ${n.attempts} attempts${n.lastError ? `: ${n.lastError}` : ''}`;
    case 'cancelled':
      return `Cancelled${n.lastError ? `: ${n.lastError}` : ''}`;
    default:
      return n.attempts > 0
        ? `Retrying (attempt ${n.attempts + 1})${n.lastError ? ` after: ${n.lastError}` : ''}`
        : 'Queued';
  }
}

export function ruleInput(rule: AlertRule, changes: Partial<AlertRuleInput> = {}): AlertRuleInput {
  const input: AlertRuleInput = {
    enabled: rule.enabled,
    threshold: rule.threshold,
    cooldownMinutes: rule.cooldownMinutes,
    channel: rule.channel,
    ...changes
  };
  if (input.channel === 'webhook') input.webhookUrl = changes.webhookUrl ?? rule.webhookUrl ?? undefined;
  else delete input.webhookUrl;
  return input;
}
