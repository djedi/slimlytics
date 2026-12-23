// Opt-in daily briefings and weekly email reports. See docs/BRIEFINGS.md.

export type BriefingCadence = 'daily' | 'weekly';

export interface BriefingSubscription {
  cadence: BriefingCadence;
  enabled: boolean;
  /** IANA time zone the schedule and report period follow. */
  timezone: string;
  /** Local hour, 0-23. */
  sendHour: number;
  /** ISO weekday, 1 = Monday; weekly reports only. */
  weekday: number;
  aiSummary: boolean;
  nextRunAt: string | null;
  lastSentAt: string | null;
}

export interface BriefingDelivery {
  id: string;
  cadence: BriefingCadence;
  subject: string;
  status: 'pending' | 'delivering' | 'delivered' | 'failed' | 'cancelled';
  attempts: number;
  lastError: string | null;
  aiSummary: boolean;
  createdAt: string;
  deliveredAt: string | null;
  nextAttemptAt: string;
}

export interface BriefingSettings {
  email: string;
  emailAvailable: boolean;
  emailVerified: boolean;
  aiAvailable: boolean;
  subscriptions: BriefingSubscription[];
  deliveries: BriefingDelivery[];
}

export type BriefingInput = Partial<Pick<BriefingSubscription, 'enabled' | 'timezone' | 'sendHour' | 'weekday' | 'aiSummary'>>;

export interface BriefingPreview {
  cadence: BriefingCadence;
  subject: string;
  text: string;
  aiSummary: boolean;
  /** Exactly what an AI summarizer would receive: aggregate figures only. */
  aiInput: unknown;
  period: { from: string; to: string; timezone: string };
}

/** A portfolio's white-label reports: the same schedule, sent to the caller's own address. */
export type ClientReportSettings = Pick<BriefingSettings, 'email' | 'emailAvailable' | 'emailVerified' | 'subscriptions'>;

export interface ClientReportPreview {
  cadence: BriefingCadence;
  subject: string;
  text: string;
  /** Only ever shown in a fully sandboxed iframe. */
  html: string;
  period: { from: string; to: string; timezone: string };
}

export const WEEKDAYS =['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
export const CADENCE_LABEL: Record<BriefingCadence, string> = { daily: 'Daily briefing', weekly: 'Weekly report' };

export const hourLabel = (hour: number) => `${String(hour).padStart(2, '0')}:00`;

export function describeSchedule(s: Pick<BriefingSubscription, 'cadence' | 'sendHour' | 'weekday' | 'timezone'>): string {
  const when = s.cadence === 'daily' ? 'Every day' : `Every ${WEEKDAYS[s.weekday - 1] ?? 'Monday'}`;
  return `${when} at ${hourLabel(s.sendHour)} (${s.timezone})`;
}

export function deliveryStatus(d: BriefingDelivery): string {
  switch (d.status) {
    case 'delivered':
      return 'Sent';
    case 'failed':
      return `Failed after ${d.attempts} attempts${d.lastError ? `: ${d.lastError}` : ''}`;
    case 'cancelled':
      return `Cancelled${d.lastError ? `: ${d.lastError}` : ''}`;
    default:
      return d.attempts > 0 ? `Retrying (attempt ${d.attempts + 1})${d.lastError ? ` after: ${d.lastError}` : ''}` : 'Queued';
  }
}

/** The browser's IANA time zone, used as the default for a new subscription. */
export function browserTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    return 'UTC';
  }
}
