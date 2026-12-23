import { defineConfig } from 'vite';

// Builds the Shopify app embed's script: one self-contained classic script, like the WordPress one,
// so the theme app extension can serve it from Shopify's CDN without a bundler.
export default defineConfig({
  build: {
    outDir: 'shopify/extensions/slimlytics/assets',
    emptyOutDir: false,
    lib: { entry: 'src/shopify-static.ts', name: 'SlimlyticsShopify', formats: ['iife'], fileName: () => 'slimlytics.js' },
    minify: 'oxc',
    rolldownOptions: { output: { strict: true } }
  }
});
