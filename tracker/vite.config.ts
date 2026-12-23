import { defineConfig } from 'vitest/config';

export default defineConfig({
  build: {
    lib: { entry: 'src/index.ts', name: 'Slimlytics', formats: ['es', 'iife'], fileName: (format) => format === 'iife' ? 'slimlytics.js' : 'slimlytics.es.js' },
    minify: 'oxc',
    // Vite 8/Rolldown omits "use strict" from IIFE output by default; keep the Vite 7 behavior.
    rolldownOptions: { output: { strict: true } }
  },
  test: {
    // Lets tests run the React Native example's own code without installing React Native.
    alias: [
      { find: /^react-native$/, replacement: new URL('./tests/stubs/react-native.ts', import.meta.url).pathname },
      { find: /^@slimlytics\/tracker\/react-native$/, replacement: new URL('./src/react-native.ts', import.meta.url).pathname }
    ],
    environment: 'jsdom',
    environmentOptions: { jsdom: { url: 'https://site.test/' } },
    restoreMocks: true
  }
});
