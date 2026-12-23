// Optional event and a consent panel. `window.slimlytics` is undefined when the app embed is off or blocked.
(() => {
  document.addEventListener('submit', (event) => {
    const product = event.target.closest('form[action$="/cart/add"]')?.dataset.product;
    if (product) window.slimlytics?.event('add_to_cart', { product });
  });

  // Shopify's own cookie banner already does this part. A custom panel must save the answer with
  // setTrackingConsent(): Shopify remembers it, and the app embed follows Shopify.
  const form = document.getElementById('analytics-consent-form');
  const change = document.getElementById('analytics-consent-change');
  const required = document.querySelector('meta[name="slimlytics-require-consent"]')?.content === 'true';
  const privacy = () => window.Shopify?.customerPrivacy;
  if (!form || !change || !window.Shopify?.loadFeatures) return;

  const show = (asking) => { form.hidden = !asking; change.hidden = asking; };
  window.Shopify.loadFeatures([{ name: 'consent-tracking-api', version: '0.1' }], (error) => {
    if (error || !privacy()) return;
    const unanswered = privacy().currentVisitorConsent().analytics === '';
    show(privacy().shouldShowBanner() || (required && unanswered));
  });
  change.addEventListener('click', () => show(true));
  form.addEventListener('click', (event) => {
    const choice = event.target.closest('[data-analytics-consent]')?.dataset.analyticsConsent;
    if (!choice || !privacy()) return;
    privacy().setTrackingConsent({ analytics: choice === 'granted' }, (error) => { if (!error) show(false); });
  });
})();
