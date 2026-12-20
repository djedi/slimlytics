import { defineConfig, devices } from '@playwright/test';
import { smokeConfig } from './support/smoke.ts';

// Authenticated deployment smoke (scripts/smoke-deployment.sh). Unlike playwright.config.ts this
// may target a remote HTTPS deployment, so it never registers accounts or seeds sites: it signs in
// as a pre-provisioned synthetic fixture. Missing or invalid configuration throws here.
const config = smokeConfig(process.env);

export default defineConfig({
  testDir: './smoke',
  outputDir: './test-results/smoke',
  forbidOnly: true,
  retries: 0,
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 20_000 },
  reporter: [['./reporter.ts']],
  use: {
    serviceWorkers: 'block',
    baseURL: config.baseURL,
    timezoneId: 'UTC',
    // Same rule as the PR suite: no artifact that could hold the fixture's session token.
    trace: 'off',
    video: 'off',
    screenshot: 'off'
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }]
});
