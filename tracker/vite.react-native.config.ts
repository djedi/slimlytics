import { defineConfig } from 'vite';

const SHARED: Record<string, RegExp> = {
  './slimlytics.es.js': /(^|\/)index(\.ts)?$/,
  './nextjs.js': /(^|\/)nextjs(\.ts)?$/
};
const shared = (id: string) => Object.keys(SHARED).find((path) => SHARED[path].test(id));

// Builds `@slimlytics/tracker/react-native`. The core and router modules stay external so every
// entry point shares one module instance (and one consent state).
export default defineConfig({
  build: {
    emptyOutDir: false,
    lib: { entry: 'src/react-native.ts', formats: ['es'], fileName: () => 'react-native.js' },
    minify: 'oxc',
    rolldownOptions: {
      external: (id) => Boolean(shared(id)),
      output: { paths: (id) => shared(id) ?? id }
    }
  }
});
