// Override at runtime with NUXT_PUBLIC_SLIMLYTICS_WRITE_KEY, NUXT_PUBLIC_SLIMLYTICS_ENDPOINT, etc.
// Everything under `public` is sent to browsers: never add API tokens here.
export default defineNuxtConfig({
  compatibilityDate: '2025-07-15',
  runtimeConfig: {
    public: {
      slimlytics: {
        writeKey: '',
        endpoint: '/api/collect',
        appendWriteKey: true,
        requireConsent: false,
        disabled: false,
        gpcMode: ''
      }
    }
  }
});
