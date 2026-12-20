import { defineConfig } from '@playwright/test';

/**
 * The tauri-driver smoke (D304): the real Tauri app, launched through
 * tauri-driver, against a scratch daemon. Windows and Linux only; tauri-driver
 * has no macOS driver to sit on. `npm run e2e:tauri` after a release build
 * (`npx tauri build --no-bundle`, or the bundle CI builds).
 */
export default defineConfig({
  testDir: '.',
  testMatch: '*.tauri.ts',
  workers: 1,
  retries: 0,
  // Above the smoke's own run deadline (RUN_MS in smoke.tauri.ts), so its
  // waits fail with their own message first; teardown has its own clock.
  timeout: 120_000,
  reporter: 'list',
  outputDir: '../../test-results/e2e-tauri',
});
