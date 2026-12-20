import { expect, test } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { env, platform } from 'node:process';

import { ScratchDaemon } from '../../src/test/scratchDaemon';
import { APP_DIR } from '../harness';

/**
 * Launches the real Tasqx Desktop binary through tauri-driver and checks that
 * it dials the scratch daemon it is pointed at and shows that daemon's task.
 * The Playwright suite proves the screens; this proves the host: the Rust
 * transport, the pipe or socket, and the window the frontend runs in.
 *
 * WebDriver is spoken over plain HTTP here (W3C endpoints), so the smoke adds
 * no client library. tauri-driver proxies to msedgedriver on Windows and
 * WebKitWebDriver on Linux; macOS has neither, so this test skips there.
 */

const DRIVER_PORT = 4444;
const DRIVER = `http://127.0.0.1:${DRIVER_PORT}`;
const EXE = platform === 'win32' ? '.exe' : '';
const APP = env['TASQX_DESKTOP_APP'] ?? join(APP_DIR, 'src-tauri', 'target', 'release', `tasqx-desktop${EXE}`);
const TAURI_DRIVER = env['TAURI_DRIVER'] ?? 'tauri-driver';
const TITLE = 'Seen from the scratch daemon';

async function webdriver<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`${DRIVER}${path}`, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const json = (await res.json()) as { value: T };
  if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${JSON.stringify(json.value)}`);
  return json.value;
}

async function until<T>(what: string, read: () => Promise<T | null>, budgetMs: number): Promise<T> {
  const deadline = Date.now() + budgetMs;
  let last: unknown = null;
  for (;;) {
    try {
      const value = await read();
      if (value !== null) return value;
    } catch (err) {
      last = err;
    }
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}${last ? `: ${String(last)}` : ''}`);
    await new Promise((done) => setTimeout(done, 250));
  }
}

test.skip(platform === 'darwin', 'tauri-driver has no macOS driver (WKWebView has no WebDriver)');

test('the real app launches against a scratch daemon and shows its task', async () => {
  expect(existsSync(APP), `no app binary at ${APP}: run \`npx tauri build --no-bundle\` first`).toBe(true);

  const daemon = new ScratchDaemon();
  let driver: ChildProcess | null = null;
  let session: string | null = null;
  try {
    daemon.cli(['add', TITLE]);
    await daemon.start();

    // The app inherits the driver's environment: TASQX_SOCK points it at the
    // scratch daemon (a bare pipe name on Windows, a socket path elsewhere),
    // and TASQX_DB is set too so nothing it might spawn reaches the real store.
    const args = env['NATIVE_DRIVER'] === undefined ? [] : ['--native-driver', env['NATIVE_DRIVER']];
    driver = spawn(TAURI_DRIVER, ['--port', String(DRIVER_PORT), ...args], {
      env: { ...daemon.env },
      stdio: ['ignore', 'inherit', 'inherit'],
    });
    const exited = new Promise<never>((_, reject) => {
      driver?.once('error', reject);
      driver?.once('exit', (code) => reject(new Error(`tauri-driver exited with ${code}`)));
    });
    await Promise.race([
      exited,
      until('tauri-driver to listen', async () => ((await webdriver<{ ready?: boolean }>('GET', '/status')) ? true : null), 30_000),
    ]);

    const created = await webdriver<{ sessionId: string }>('POST', '/session', {
      capabilities: { alwaysMatch: { browserName: 'wry', 'tauri:options': { application: resolve(APP) } } },
    });
    session = created.sessionId;
    const text = (script: string) =>
      webdriver<string | null>('POST', `/session/${session}/execute/sync`, { script, args: [] });

    const status = await until(
      'the connection to go live',
      async () => {
        const value = await text(
          "const el = document.querySelector('[data-testid=\"connection-status\"]'); return el && el.textContent;",
        );
        return value === 'live' ? value : null;
      },
      60_000,
    );
    expect(status).toBe('live');

    await until(
      'the daemon task on the dashboard',
      async () => ((await text('return document.body.innerText;'))?.includes(TITLE) ? true : null),
      30_000,
    );
  } finally {
    if (session !== null) await webdriver('DELETE', `/session/${session}`).catch(() => undefined);
    driver?.kill();
    await daemon.dispose();
  }
});
