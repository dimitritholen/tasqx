import { build } from 'vite';

import { APP_DIR } from './harness';
import { ensureBinary } from '../src/test/scratchDaemon';

/**
 * Once per run: the tasqx binary every file's daemon runs, and a fresh
 * production build for every file's preview server to serve. Always rebuilt,
 * so the suite never passes against a stale `dist/`.
 */
export default async function globalSetup(): Promise<void> {
  ensureBinary();
  await build({ root: APP_DIR, logLevel: 'error' });
}
