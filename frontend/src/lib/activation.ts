/** Steps from visitor to active workspace, measured on Slimlytics' own site (docs/POSITIONING.md). */
export type ActivationStep = 'signup' | 'first_site_added';

/**
 * Records an activation step with the page's first-party tracker. Only the name is sent: no
 * account, site or form data. The tracker applies DNT, GPC and the ignore link itself. Call this
 * before navigating to a site's dashboard, whose private URL the tracker refuses to record.
 */
export function trackActivation(step: ActivationStep): void {
  try {
    (globalThis as { Slimlytics?: { event?: (name: string) => unknown } }).Slimlytics?.event?.(step);
  } catch {
    /* Measurement must never interrupt signup or setup. */
  }
}
