import adapter from '@sveltejs/adapter-node';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vitest/config';

// Docker dev (compose.dev.yaml) serves Vite behind Caddy, so the browser reaches the HMR
// websocket on Caddy's published port rather than Vite's own. Polling is opt-in for file
// systems that do not deliver change events into the container.
const hmrClientPort = Number(process.env.VITE_HMR_CLIENT_PORT) || undefined;
const usePolling = process.env.VITE_WATCH_POLLING === 'true';

export default defineConfig({
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter(),
      // Inline the shared app/marketing stylesheet so server-rendered pages paint without a
      // render-blocking CSS request. The large API reference stylesheet stays external.
      inlineStyleThreshold: 64 * 1024
    })
  ],
  resolve: { conditions: ['browser'] },
  server: {
    hmr: hmrClientPort ? { clientPort: hmrClientPort } : undefined,
    watch: usePolling ? { usePolling: true, interval: 300 } : undefined
  },
  // Browser specs under e2e/ run with Playwright against the production stack, not Vitest.
  test: {
    environment: 'jsdom',
    setupFiles: ['./tests/setup.ts'],
    restoreMocks: true,
    exclude: ['**/node_modules/**', 'e2e/**']
  }
});
