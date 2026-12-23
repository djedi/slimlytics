import { defineConfig, devices } from '@playwright/test';

// Heatmap checks in real browser layout engines. Every request is answered by the test, so this
// needs no backend, account or network: only `tracker/dist` and the built frontend.
const port = 4163;

export default defineConfig({
  testDir: './heatmap',
  outputDir: './test-results/heatmap',
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  timeout: 30_000,
  reporter: [['list']],
  use: { baseURL: `http://127.0.0.1:${port}`, timezoneId: 'UTC', trace: 'off', video: 'off', screenshot: 'off' },
  webServer: {
    command: `npm --prefix .. run preview -- --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/login`,
    reuseExistingServer: false
  },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
    { name: 'webkit', use: { ...devices['Desktop Safari'] } },
    // The locally installed Google Chrome, for machines without Playwright's browsers.
    { name: 'chrome', use: { ...devices['Desktop Chrome'], channel: 'chrome' } }
  ]
});
