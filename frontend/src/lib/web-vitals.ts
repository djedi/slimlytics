import type { WebVitalMetric, WebVitalRating, WebVitalSummary } from './api.ts';

export const VITAL_NAMES: Record<WebVitalMetric, string> = {
  LCP: 'Largest Contentful Paint',
  INP: 'Interaction to Next Paint',
  CLS: 'Cumulative Layout Shift'
};

export const RATING_LABELS: Record<WebVitalRating, string> = {
  good: 'Good',
  'needs-improvement': 'Needs improvement',
  poor: 'Poor'
};

export const DEVICE_LABELS: Record<string, string> = {
  desktop: 'Desktop',
  mobile: 'Mobile',
  tablet: 'Tablet',
  unknown: 'Unknown'
};

/** LCP in seconds, INP in milliseconds, CLS unitless; `—` when there is no value. */
export function formatVital(metric: WebVitalMetric, value: number | null | undefined): string {
  if (value === null || value === undefined) return '—';
  if (metric === 'LCP') return `${(value / 1000).toFixed(2)} s`;
  if (metric === 'INP') return `${Math.round(value)} ms`;
  return value.toFixed(2);
}

export const vital = (metrics: WebVitalSummary[], metric: WebVitalMetric) =>
  metrics.find((item) => item.metric === metric);

export const hasSamples = (metrics: WebVitalSummary[]) => metrics.some((item) => item.samples > 0);
