// @vitest-environment node
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { execPath } from 'node:process';

import { removeScratch, scratchFolder, sweepScratch } from './scratchFolder';

describe('the scratch folder', () => {
  let base: string;
  beforeEach(() => {
    base = scratchFolder();
  });
  afterEach(() => {
    removeScratch(base);
  });

  it('is gone after it is removed, with what is in it', () => {
    const folder = scratchFolder(base);
    writeFileSync(join(folder, 'tasks.db'), 'x');
    removeScratch(folder);
    expect(existsSync(folder)).toBe(false);
  });

  it('is swept when the process that made it is gone, and no other name is', () => {
    const gone = spawnSync(execPath, ['-e', '']).pid;
    const mine = scratchFolder(base);
    for (const name of [`tasqx-desktop-${gone}-abc123`, `tasqx-desktop-${gone}`, `tasqx-${gone}-abc123`]) {
      mkdirSync(join(base, name));
    }
    sweepScratch(base);
    const left = readdirSync(base).map((name) => join(base, name));
    expect(left.sort()).toEqual([join(base, `tasqx-${gone}-abc123`), join(base, `tasqx-desktop-${gone}`), mine].sort());
  });
});
