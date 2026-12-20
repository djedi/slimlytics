import type { Reporter, TestCase, TestResult, FullResult } from '@playwright/test/reporter';

// The default reporter includes assertion values and browser call logs on failure.
export default class Summary implements Reporter {
  printsToStdio() { return true; }
  onTestEnd(test: TestCase, result: TestResult) {
    console.log(`${test.parent.project()?.name}: ${test.title}: ${result.status}`);
  }
  onError() { console.error('Playwright runner error; reproduce locally using docs/E2E.md'); }
  onEnd(result: FullResult) { console.log(`Browser suite: ${result.status}`); }
}
