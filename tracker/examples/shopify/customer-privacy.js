// Offline preview only: imitates the parts of Shopify's Customer Privacy API that the example uses.
// A real store gets the API from Shopify; never copy this file into a theme.
(() => {
  const KEY = 'preview-visitor-consent';
  const region = document.querySelector('meta[name="preview-consent-region"]')?.content === 'true';
  const read = () => localStorage.getItem(KEY) ?? '';
  const customerPrivacy = {
    analyticsProcessingAllowed: () => read() === 'yes' || (read() === '' && !region),
    currentVisitorConsent: () => ({ analytics: read(), marketing: '', preferences: '', sale_of_data: '' }),
    shouldShowBanner: () => region && read() === '',
    setTrackingConsent(consent, callback) {
      localStorage.setItem(KEY, consent.analytics ? 'yes' : 'no');
      document.dispatchEvent(new CustomEvent('visitorConsentCollected', {
        detail: { analyticsAllowed: customerPrivacy.analyticsProcessingAllowed() }
      }));
      callback?.();
    }
  };
  window.Shopify = {
    loadFeatures(_features, callback) {
      setTimeout(() => {
        window.Shopify.customerPrivacy = customerPrivacy;
        callback();
      });
    }
  };
})();
