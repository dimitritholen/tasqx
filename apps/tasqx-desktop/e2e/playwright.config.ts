import { defineConfig, devices } from '@playwright/test';
import { env } from 'node:process';

/**
 * The desktop e2e suite (D304): the built frontend in Chromium, served by
 * `vite preview` and bridged to a real `tasqx daemon` on a scratch store.
 * Every spec file gets its own daemon, store, socket and preview server
 * (harness.ts), so files run in parallel and never see each other's data.
 *
 * `npm run e2e` from apps/tasqx-desktop. It needs the tasqx-cli debug build,
 * which global-setup.ts builds when it is missing.
 */
export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.ts',
  globalSetup: './global-setup.ts',
  // One file at a time per worker, its tests in order: they share the file's
  // daemon. Parallelism comes from files, each on its own daemon.
  fullyParallel: false,
  workers: env['CI'] ? 2 : 4,
  // No retries: a test that needs one is a flake, and the suite is held to none.
  retries: 0,
  forbidOnly: Boolean(env['CI']),
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: env['CI'] ? [['list'], ['github']] : 'list',
  outputDir: '../test-results/e2e',
  use: {
    ...devices['Desktop Chrome'],
    // Wide: the inspector is a column, as in the 1280x800 Tauri window.
    viewport: { width: 1280, height: 800 },
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
});
