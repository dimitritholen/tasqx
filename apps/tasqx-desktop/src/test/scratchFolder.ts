import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { env, kill, pid } from 'node:process';

/**
 * A folder in the system's temporary one for a test that needs the real file
 * system. Tests only. Its name carries the id of the process that made it, so
 * the first folder of a later run can tell which ones a killed run left: those
 * whose process is gone. TASQX_KEEP_SCRATCH=1 keeps every folder for a look.
 */

const PREFIX = 'tasqx-desktop-';
let swept = false;

export function scratchFolder(base = tmpdir()): string {
  if (!swept) {
    swept = true;
    sweepScratch(base);
  }
  return mkdtempSync(join(base, `${PREFIX}${pid}-`));
}

/**
 * A folder that will not go fails no test, and is named: a process that still
 * uses it is one that a test forgot.
 */
export function removeScratch(folder: string): void {
  const keep = env['TASQX_KEEP_SCRATCH'];
  if (keep !== undefined && keep !== '' && keep !== '0') {
    console.warn(`kept ${folder}`);
    return;
  }
  try {
    // The OS can lag a beat behind a daemon's exit in releasing its files.
    rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  } catch (err) {
    console.warn(`could not remove ${folder}: ${String(err)}. A later run tries again`);
  }
}

export function sweepScratch(base: string): void {
  for (const name of readdirSync(base)) {
    const owner = /^tasqx-desktop-(\d+)-\w{6}$/.exec(name)?.[1];
    if (owner !== undefined && !isRunning(Number(owner))) removeScratch(join(base, name));
  }
}

function isRunning(id: number): boolean {
  try {
    kill(id, 0);
    return true;
  } catch (err) {
    // Any other answer, such as EPERM, is about a process that is there.
    return (err as NodeJS.ErrnoException).code !== 'ESRCH';
  }
}
