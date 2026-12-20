import { defineConfig, devices } from '@playwright/test';

// Runs against an already-running production stack (the Compose smoke stack in CI). There is
// no dev server. Never seed a remote deployment.
const baseURL = process.env.E2E_BASE_URL;
if (!baseURL || !/^http:\/\/(127\.0\.0\.1|localhost):\d+$/.test(baseURL))
  throw new Error('Set E2E_BASE_URL to a disposable loopback stack with an explicit port');

export default defineConfig({
  testDir: './specs',
  outputDir: './test-results',
  fullyParallel: false,
  forbidOnly: Boolean(process.env.CI),
  // A flaky pass would hide a real cross-browser bug; failures must be looked at.
  retries: 0,
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  // Only the list reporter: Playwright's own JSON/HTML reports embed unsanitized call logs.
  reporter: [['list']],
  use: {
    baseURL,
    // Traces, videos and HAR files capture request headers and storage (access tokens), so the
    // only diagnostic kept is the sanitized report.
    timezoneId: 'UTC',
    trace: 'off',
    video: 'off',
    screenshot: 'off'
  },
  // Desktop device profiles send ordinary browser user agents; the default headless Chromium
  // agent says "HeadlessChrome" and would be classified as a bot.
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
    { name: 'webkit', use: { ...devices['Desktop Safari'] } }
  ]
});
