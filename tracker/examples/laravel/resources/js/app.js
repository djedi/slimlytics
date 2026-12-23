import {
  describeDiagnostics,
  readLaravelConfig,
  resolveLaravelOptions,
  startLaravelTracking
} from '@slimlytics/tracker/laravel';

// Settings come from the Blade partial (config/services.php), not from Vite env variables.
const analytics = startLaravelTracking(resolveLaravelOptions(readLaravelConfig(document)));

// Installation diagnostics: open the browser console to check the setup.
window.slimlytics = { analytics, status: () => describeDiagnostics(analytics.diagnostics()) };

// Delegated listeners keep working after wire:navigate / Inertia / Turbo swap the page body.
document.addEventListener('click', (event) => {
  const target = event.target instanceof Element ? event.target : null;
  const consent = target?.closest('[data-slimlytics-consent]');
  if (consent) {
    analytics.consent(consent.getAttribute('data-slimlytics-consent') === 'granted' ? 'granted' : 'denied');
    document.getElementById('consent-banner')?.remove();
    return;
  }
  const button = target?.closest('[data-slimlytics-event]');
  if (button) {
    const plan = button.getAttribute('data-slimlytics-plan');
    analytics.event(button.getAttribute('data-slimlytics-event'), plan ? { plan } : undefined);
  }
});
