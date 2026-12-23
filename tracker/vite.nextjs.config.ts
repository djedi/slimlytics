import { defineConfig } from 'vite';

const CORE = /(^|\/)index(\.ts)?$/;

// Builds `@slimlytics/tracker/nextjs` next to the main bundle. The core tracker stays external so
// the app and the integration share one module instance (and one opt-out/consent state).
export default defineConfig({
  build: {
    emptyOutDir: false,
    lib: { entry: 'src/nextjs.ts', formats: ['es'], fileName: () => 'nextjs.js' },
    minify: 'oxc',
    rolldownOptions: {
      external: (id) => CORE.test(id),
      output: { paths: (id) => (CORE.test(id) ? './slimlytics.es.js' : id) }
    }
  }
});
