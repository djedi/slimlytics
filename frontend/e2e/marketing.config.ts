import { defineConfig, devices } from '@playwright/test';

// Homepage and /demo in real browsers: layout, contrast, keyboard use, page weight and measured
// calls to action. The spec answers the tracker's requests, so no backend or network is needed.
const port = 4164;

export default defineConfig({
  testDir: './marketing',
  outputDir: './test-results/marketing',
  forbidOnly: Boolean(process.env.CI),
  fullyParallel: true,
  workers: 4,
  retries: 0,
  timeout: 30_000,
  reporter: [['list']],
  use: { baseURL: `http://127.0.0.1:${port}`, timezoneId: 'UTC', trace: 'off', video: 'off', screenshot: 'off' },
  webServer: {
    command: `npm --prefix .. run preview -- --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}/demo`,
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
