// Optional events and a remembered consent choice. Loaded with `defer` after {% slimlytics %}.
(() => {
  const analytics = window.slimlytics; // undefined if the script was blocked
  if (!analytics) return;

  document.addEventListener('click', (event) => {
    const button = event.target.closest('[data-analytics-event]');
    if (button) analytics.event(button.dataset.analyticsEvent, { plan: button.dataset.analyticsPlan });
  });

  // Every Django page is a new document that starts without consent, so remember the answer.
  const required = document.querySelector('meta[name="slimlytics-require-consent"]')?.content === 'true';
  const panel = document.getElementById('analytics-consent');
  if (!required || !panel) return;
  const KEY = 'analytics-consent';
  const form = document.getElementById('analytics-consent-form');
  const change = document.getElementById('analytics-consent-change');
  const read = () => { try { return localStorage.getItem(KEY); } catch { return null; } };
  const show = (asking) => { form.hidden = !asking; change.hidden = asking; };

  const syncChoice = () => {
    const saved = read();
    analytics.consent(saved === 'granted' ? 'granted' : 'denied');
    show(saved !== 'granted' && saved !== 'denied');
  };
  syncChoice();
  window.addEventListener('storage', (event) => {
    if (event.key === KEY || event.key === null) syncChoice();
  });
  window.addEventListener('pageshow', (event) => {
    if (event.persisted) syncChoice();
  });
  panel.hidden = false;

  change.addEventListener('click', () => show(true));
  form.addEventListener('click', (event) => {
    const choice = event.target.closest('[data-analytics-consent]')?.dataset.analyticsConsent;
    if (!choice) return;
    analytics.consent(choice);
    try { localStorage.setItem(KEY, choice); } catch { /* storage blocked: ask again next page */ }
    show(false);
  });
})();
