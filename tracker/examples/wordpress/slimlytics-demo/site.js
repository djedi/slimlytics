// Optional events and a remembered consent choice. Enqueued with "slimlytics" as a dependency.
(() => {
  const analytics = window.slimlytics; // undefined if the script was blocked
  if (!analytics) return;

  document.addEventListener('click', (event) => {
    const button = event.target.closest('[data-analytics-event]');
    if (button) analytics.event(button.dataset.analyticsEvent, { plan: button.dataset.analyticsPlan });
  });

  // Every WordPress page is a new document that starts without consent, so remember the answer.
  // Skip this part when a consent plugin supports the WP Consent API: the tracker follows it.
  const required = document.querySelector('meta[name="slimlytics-require-consent"]')?.content === 'true';
  const panel = document.getElementById('analytics-consent');
  if (!required || !panel || typeof window.wp_has_consent === 'function') return;
  const KEY = 'analytics-consent';
  const form = document.getElementById('analytics-consent-form');
  const change = document.getElementById('analytics-consent-change');
  const read = () => { try { return localStorage.getItem(KEY); } catch { return null; } };
  const show = (asking) => { form.hidden = !asking; change.hidden = asking; };

  // A deferred provider can load after this script. Never restore a demo
  // grant once the WP Consent API has taken over.
  let managed = false;
  const providerActive = () => {
    managed ||= typeof window.wp_has_consent === 'function';
    if (managed) panel.hidden = true;
    return managed;
  };
  const syncChoice = () => {
    if (providerActive()) return;
    panel.hidden = false;
    const saved = read();
    analytics.consent(saved === 'granted' ? 'granted' : 'denied');
    show(saved !== 'granted' && saved !== 'denied');
  };
  // Read the latest choice after deferred providers run, even if another tab
  // changes storage during startup. Only then listen for subsequent changes.
  const start = () => {
    syncChoice();
    window.addEventListener('storage', (event) => {
      if (event.key === KEY || event.key === null) syncChoice();
    });
    window.addEventListener('pageshow', (event) => {
      if (event.persisted) syncChoice();
    });
  };
  if (document.readyState === 'complete') start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
  window.addEventListener('wp_consent_type_defined', providerActive, { capture: true });
  document.addEventListener('wp_listen_for_consent_change', providerActive);


  change.addEventListener('click', () => show(true));
  form.addEventListener('click', (event) => {
    if (providerActive()) return;
    const choice = event.target.closest('[data-analytics-consent]')?.dataset.analyticsConsent;
    if (!choice) return;
    analytics.consent(choice);
    try { localStorage.setItem(KEY, choice); } catch { /* storage blocked: ask again next page */ }
    show(false);
  });
})();
