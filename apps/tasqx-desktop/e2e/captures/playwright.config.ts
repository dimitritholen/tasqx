import { resolve } from 'node:path';

import { defineConfig, devices } from '@playwright/test';

import { APP_DIR } from '../harness';

/**
 * The pictures of the Desktop app page, not a test suite: `npm run captures`.
 * The same harness as the e2e suite (a scratch daemon and store), one worker,
 * so the files are written in a fixed order.
 */
export default defineConfig({
  metadata: { images: resolve(APP_DIR, '..', '..', 'docs', 'wiki', 'img') },
  testDir: '.',
  testMatch: 'captures.spec.ts',
  globalSetup: '../global-setup.ts',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 120_000,
  expect: { timeout: 15_000 },
  reporter: 'list',
  outputDir: '../../test-results/captures',
  use: { ...devices['Desktop Chrome'] },
});
