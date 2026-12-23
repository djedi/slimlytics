import { defineConfig } from 'vite';

// Builds the WordPress plugin's script: one self-contained classic script, like the Django one, so
// wp_enqueue_script() and caching plugins can serve it without a bundler.
export default defineConfig({
  build: {
    outDir: 'wordpress/slimlytics/assets',
    emptyOutDir: false,
    lib: { entry: 'src/wordpress-static.ts', name: 'SlimlyticsWordPress', formats: ['iife'], fileName: () => 'slimlytics.js' },
    minify: 'oxc',
    rolldownOptions: { output: { strict: true } }
  }
});
