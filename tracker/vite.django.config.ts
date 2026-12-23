import { defineConfig } from 'vite';

// Builds the Django app's static script. Unlike the npm entry points it bundles everything, and it
// is a classic script so it loads from a CDN-hosted STATIC_URL without CORS headers.
export default defineConfig({
  build: {
    outDir: 'django/slimlytics_django/static/slimlytics_django',
    emptyOutDir: false,
    lib: { entry: 'src/django-static.ts', name: 'SlimlyticsDjango', formats: ['iife'], fileName: () => 'slimlytics.js' },
    minify: 'oxc',
    rolldownOptions: { output: { strict: true } }
  }
});
