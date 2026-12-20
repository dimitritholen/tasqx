import { expect, test } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { createServer } from 'node:net';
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

/** Each request is bounded, so a wedged driver fails the test instead of hanging it. */
const REQUEST_MS = 30_000;
/** Session creation launches the app, and a cold WebView start is slow. */
const SESSION_MS = 90_000;
const EXE = platform === 'win32' ? '.exe' : '';
const APP = env['TASQX_DESKTOP_APP'] ?? join(APP_DIR, 'src-tauri', 'target', 'release', `tasqx-desktop${EXE}`);
const TAURI_DRIVER = env['TAURI_DRIVER'] ?? 'tauri-driver';
const TITLE = 'Seen from the scratch daemon';

/**
 * A port nothing listens on right now, for this run alone: a fixed 4444/4445
 * could be answered by a driver an earlier run left behind, which would launch
 * the app outside this test's scratch environment.
 */
async function freePort(): Promise<number> {
  const server = createServer();
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const address = server.address();
  server.close();
  await once(server, 'close');
  if (address === null || typeof address === 'string') throw new Error('no port from the OS');
  return address.port;
}

function webdriverAt(base: string) {
  return async function webdriver<T>(method: string, path: string, body?: unknown, budgetMs = REQUEST_MS): Promise<T> {
    const res = await fetch(`${base}${path}`, {
      method,
      headers: { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(budgetMs),
    });
    const json = (await res.json()) as { value: T };
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${JSON.stringify(json.value)}`);
    return json.value;
  };
}

/** Ends the driver this test started and waits until it is gone, bounded. */
async function reap(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = once(child, 'exit');
  child.kill();
  const timedOut = await Promise.race([
    exited.then(() => false),
    new Promise<boolean>((done) => setTimeout(() => done(true), 5_000)),
  ]);
  if (timedOut) {
    child.kill('SIGKILL');
    await exited;
  }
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
  const port = await freePort();
  const nativePort = await freePort();
  const webdriver = webdriverAt(`http://127.0.0.1:${port}`);
  let driver: ChildProcess | null = null;
  let session: string | null = null;
  try {
    daemon.cli(['add', TITLE]);
    await daemon.start();

    // The app inherits the driver's environment: TASQX_SOCK points it at the
    // scratch daemon (a bare pipe name on Windows, a socket path elsewhere),
    // and TASQX_DB is set too so nothing it might spawn reaches the real store.
    const args = env['NATIVE_DRIVER'] === undefined ? [] : ['--native-driver', env['NATIVE_DRIVER']];
    driver = spawn(TAURI_DRIVER, ['--port', String(port), '--native-port', String(nativePort), ...args], {
      env: { ...daemon.env },
      stdio: ['ignore', 'inherit', 'inherit'],
    });
    const exited = new Promise<never>((_, reject) => {
      driver?.once('error', reject);
      driver?.once('exit', (code) => reject(new Error(`tauri-driver exited with ${code}`)));
    });
    await Promise.race([
      exited,
      until(
        'tauri-driver to report ready',
        async () => ((await webdriver<{ ready?: boolean }>('GET', '/status')).ready === true ? true : null),
        30_000,
      ),
    ]);

    const created = await webdriver<{ sessionId: string }>(
      'POST',
      '/session',
      { capabilities: { alwaysMatch: { browserName: 'wry', 'tauri:options': { application: resolve(APP) } } } },
      SESSION_MS,
    );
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
    // Each step bounded and independent: a session that will not close still
    // lets the driver be reaped, and a driver that will not die still lets the
    // scratch store go.
    if (session !== null) await webdriver('DELETE', `/session/${session}`, undefined, 10_000).catch(() => undefined);
    if (driver !== null) await reap(driver).catch(() => undefined);
    await daemon.dispose();
  }
});
