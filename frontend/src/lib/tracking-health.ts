import type { InstallationCheck, InstallationCheckId, TrackingCadence } from '#lib/api.ts';

export type HealthTone = 'ok' | 'neutral' | 'warn' | 'danger';

const headlines: Record<TrackingCadence['state'], string> = {
  noData: 'Waiting for events',
  healthy: 'Receiving events',
  quiet: 'Quiet, as usual',
  delayed: 'Slower than usual',
  outage: 'Likely outage'
};

export function cadenceHeadline(cadence: TrackingCadence | undefined): string {
  return headlines[cadence?.state ?? 'noData'];
}

export function cadenceTone(cadence: TrackingCadence | undefined): HealthTone {
  switch (cadence?.state) {
    case 'healthy': return 'ok';
    case 'delayed': return 'warn';
    case 'outage': return 'danger';
    default: return 'neutral';
  }
}

export const checkLabels: Record<InstallationCheckId, string> = {
  page: 'Page reachable',
  scriptTag: 'Script on the page',
  duplicateScripts: 'Duplicate scripts',
  firstPartyProxy: 'First-party proxy',
  scriptLoad: 'Script loads',
  beacon: 'Collection route',
  writeKey: 'Write key',
  origin: 'Allowed origin',
  csp: 'Content-Security-Policy',
  spa: 'Single-page navigation',
  ingestion: 'Events received'
};

const order = { fail: 0, warn: 1, pass: 2, skip: 3 } as const;

/** Failures first, then warnings, passes and skipped checks, keeping server order within each. */
export function sortChecks(checks: InstallationCheck[]): InstallationCheck[] {
  return checks.map((check, index) => ({ check, index }))
    .sort((a, b) => order[a.check.status] - order[b.check.status] || a.index - b.index)
    .map(({ check }) => check);
}

export function checkTally(checks: InstallationCheck[]): string {
  const failed = checks.filter((check) => check.status === 'fail').length;
  const warnings = checks.filter((check) => check.status === 'warn').length;
  if (!failed && !warnings) return 'All checks passed';
  return [failed && `${failed} failed`, warnings && `${warnings} warning${warnings === 1 ? '' : 's'}`].filter(Boolean).join(' · ');
}

/** A path on the site's own domain, as the backend accepts it; anything else is refused here first. */
export function validCheckPath(value: string): boolean {
  return value === '' || (/^\/(?!\/)/.test(value) && value.length <= 512 && !/[\s\\#?\u0000-\u001f]/.test(value));
}
