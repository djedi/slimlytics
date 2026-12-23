import { defineConfig } from 'astro/config';
import { loadEnv } from 'vite';
import { slimlytics } from '@slimlytics/tracker/astro';

// Load only PUBLIC_* variables: everything passed to slimlytics() is bundled into the browser.
// API tokens are refused and fail the build without being printed.
const mode = process.argv.includes('dev') ? 'development' : 'production';
const env = loadEnv(mode, process.cwd(), 'PUBLIC_');

export default defineConfig({
  integrations: [
    slimlytics({
      writeKey: env.PUBLIC_SLIMLYTICS_WRITE_KEY,
      endpoint: env.PUBLIC_SLIMLYTICS_ENDPOINT || '/api/collect',
      appendWriteKey: env.PUBLIC_SLIMLYTICS_APPEND_WRITE_KEY !== 'false',
      disabled: env.PUBLIC_SLIMLYTICS_DISABLED === 'true',
      // Start denied when a consent banner is required; the banner grants it after opt-in.
      consent: env.PUBLIC_SLIMLYTICS_REQUIRE_CONSENT === 'true' ? 'denied' : 'granted'
    })
  ]
});
