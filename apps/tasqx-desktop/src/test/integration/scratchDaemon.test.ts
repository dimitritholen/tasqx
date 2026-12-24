// @vitest-environment node
import { mkdirSync, writeFileSync } from 'node:fs';
import { delimiter, dirname, join } from 'node:path';
import { env, platform } from 'node:process';

import { BIN, ScratchDaemon } from '../scratchDaemon';
import { removeScratch, scratchFolder } from '../scratchFolder';

/**
 * The scratch daemon owns its whole world, not just its store and socket: a
 * developer's config (token attribution, an OTLP port) or a pinned clock in
 * the shell that runs the tests must not reach it.
 */
describe('the scratch daemon', { timeout: 60_000 }, () => {
  const saved = { now: env['TASQX_NOW'], config: env['TASQX_CONFIG_DIR'] };
  let daemon: ScratchDaemon | null = null;

  beforeEach(() => {
    env['TASQX_NOW'] = '2026-01-02T03:04:05Z';
    env['TASQX_CONFIG_DIR'] = join('nowhere', 'the-developers-config');
  });

  afterEach(async () => {
    await daemon?.dispose();
    daemon = null;
    for (const [key, value] of [
      ['TASQX_NOW', saved.now],
      ['TASQX_CONFIG_DIR', saved.config],
    ] as const) {
      if (value === undefined) delete env[key];
      else env[key] = value;
    }
  });

  it('starts under a shell that pinned the clock, which a daemon refuses to serve', async () => {
    daemon = new ScratchDaemon();
    await daemon.start();
    expect(daemon.running).toBe(true);
  });

  // Windows env names are case-insensitive: a child sees `tasqx_now` as
  // TASQX_NOW, so a copy that drops only the upper-case key still pins it.
  it.runIf(platform === 'win32')('drops a pinned clock whatever case the shell spelt it in', async () => {
    delete env['TASQX_NOW'];
    env['TasQx_Now'] = '2026-01-02T03:04:05Z';
    try {
      daemon = new ScratchDaemon();
      expect(Object.keys(daemon.env).filter((key) => key.toUpperCase() === 'TASQX_NOW')).toEqual([]);
      await daemon.start();
      expect(daemon.running).toBe(true);
    } finally {
      delete env['TasQx_Now'];
    }
  });

  it('reads its config from its own scratch directory', () => {
    daemon = new ScratchDaemon();
    expect(daemon.cli(['config', 'path']).trim()).toBe(join(daemon.scratch, 'config.toml'));
  });

  // `tasqx sync setup` looks for its connector on the PATH alone. A developer
  // has one installed there, of some other version, and CI has none.
  it.each(platform === 'win32' ? ['PATH', 'Path'] : ['PATH'])('runs the connector of this build, whatever is on the %s', (name) => {
    const installed = scratchFolder();
    const connector = `tasqx-remote-dir${platform === 'win32' ? '.exe' : ''}`;
    writeFileSync(join(installed, connector), 'not a program', { mode: 0o755 });
    mkdirSync(join(installed, 'copy'));
    const own = Object.entries(env).filter(([key]) => key.toUpperCase() === 'PATH');
    for (const [key] of own) delete env[key];
    env[name] = installed;
    try {
      daemon = new ScratchDaemon();
      const paths = Object.entries(daemon.env).filter(([key]) => key.toUpperCase() === 'PATH');
      expect(paths).toEqual([['PATH', [dirname(BIN), installed].join(delimiter)]]);
      daemon.syncThrough(join(installed, 'copy'));
      expect(JSON.parse(daemon.cli(['--json', 'sync', '--status']))).toMatchObject({ set_up: true, connector: 'dir', problem: null });
    } finally {
      delete env[name];
      for (const [key, value] of own) env[key] = value;
      removeScratch(installed);
    }
  });

  it('still takes a clock a call pins on purpose', () => {
    daemon = new ScratchDaemon();
    const pinned = '2025-06-07T08:09:10Z';
    const added = JSON.parse(daemon.cli(['--json', 'add', 'Pinned'], { env: { TASQX_NOW: pinned } })) as { id: string };
    // A UUIDv7 carries its creation time in the first 48 bits.
    const ms = parseInt(added.id.replace(/-/g, '').slice(0, 12), 16);
    expect(new Date(ms).toISOString()).toBe('2025-06-07T08:09:10.000Z');
  });
});
