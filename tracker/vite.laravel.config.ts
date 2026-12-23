import { defineConfig } from 'vite';

const SHARED: Record<string, RegExp> = {
  './slimlytics.es.js': /(^|\/)index(\.ts)?$/,
  './nextjs.js': /(^|\/)nextjs(\.ts)?$/,
  './nuxt.js': /(^|\/)nuxt(\.ts)?$/
};
const shared = (id: string) => Object.keys(SHARED).find((path) => SHARED[path].test(id));

// Builds `@slimlytics/tracker/laravel`. The core and router modules stay external so every
// entry point shares one module instance (and one opt-out/consent state).
export default defineConfig({
  build: {
    emptyOutDir: false,
    lib: { entry: 'src/laravel.ts', formats: ['es'], fileName: () => 'laravel.js' },
    minify: 'oxc',
    rolldownOptions: {
      external: (id) => Boolean(shared(id)),
      output: { paths: (id) => shared(id) ?? id }
    }
  }
});
