// @vitest-environment node
import { join } from 'node:path';
import { env, platform } from 'node:process';

import { ScratchDaemon } from '../scratchDaemon';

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

  it('still takes a clock a call pins on purpose', () => {
    daemon = new ScratchDaemon();
    const pinned = '2025-06-07T08:09:10Z';
    const added = JSON.parse(daemon.cli(['--json', 'add', 'Pinned'], { env: { TASQX_NOW: pinned } })) as { id: string };
    // A UUIDv7 carries its creation time in the first 48 bits.
    const ms = parseInt(added.id.replace(/-/g, '').slice(0, 12), 16);
    expect(new Date(ms).toISOString()).toBe('2025-06-07T08:09:10.000Z');
  });
});
