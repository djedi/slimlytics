import { defineConfig } from 'vitest/config';

export default defineConfig({
  build: {
    lib: { entry: 'src/index.ts', name: 'Slimlytics', formats: ['es', 'iife'], fileName: (format) => format === 'iife' ? 'slimlytics.js' : 'slimlytics.es.js' },
    minify: 'oxc',
    // Vite 8/Rolldown omits "use strict" from IIFE output by default; keep the Vite 7 behavior.
    rolldownOptions: { output: { strict: true } }
  },
  test: { environment: 'jsdom', environmentOptions: { jsdom: { url: 'https://site.test/' } }, restoreMocks: true }
});
