import { expect, test as base } from '@playwright/test';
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

/**
 * One deadline for the whole run, well inside the Playwright test timeout
 * (e2e/tauri/playwright.config.ts), so every wait below fails with its own
 * message before Playwright gives up on the test.
 */
const RUN_MS = 100_000;
/** Cleanup runs as fixture teardown, on its own clock, even after a test timeout. */
const TEARDOWN_MS = 30_000;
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

type WebDriver = <T>(method: string, path: string, body?: unknown, budgetMs?: number) => Promise<T>;

function webdriverAt(base: string): WebDriver {
  return async function webdriver<T>(method: string, path: string, body?: unknown, budgetMs = REQUEST_MS): Promise<T> {
    const res = await fetch(`${base}${path}`, {
      method,
      headers: { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(Math.max(1, budgetMs)),
    });
    const json = (await res.json()) as { value: T };
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${JSON.stringify(json.value)}`);
    return json.value;
  };
}

/** Resolves true when `child` exits within `ms`, false when it does not. */
async function exitsWithin(child: ChildProcess, ms: number): Promise<boolean> {
  if (child.exitCode !== null || child.signalCode !== null) return true;
  let timer: NodeJS.Timeout | undefined;
  const exited = once(child, 'exit').then(() => true);
  const late = new Promise<boolean>((done) => (timer = setTimeout(() => done(false), ms)));
  return Promise.race([exited, late]).finally(() => clearTimeout(timer));
}

/** Ends the driver this test started and waits until it is gone, bounded twice over. */
async function reap(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return;
  child.kill();
  if (await exitsWithin(child, 5_000)) return;
  child.kill('SIGKILL');
  if (!(await exitsWithin(child, 5_000))) throw new Error(`tauri-driver (pid ${child.pid}) outlived SIGKILL`);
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

/** What the run owns: everything here is let go by the fixture, not the test. */
interface Native {
  daemon: ScratchDaemon;
  port: number;
  nativePort: number;
  webdriver: WebDriver;
  driver: ChildProcess | null;
  session: string | null;
}

const test = base.extend<{ native: Native }>({
  native: [
    // eslint-disable-next-line no-empty-pattern -- Playwright reads the fixture's dependencies off this pattern.
    async ({}, use) => {
      const port = await freePort();
      const nativePort = await freePort();
      const native: Native = {
        daemon: new ScratchDaemon(),
        port,
        nativePort,
        webdriver: webdriverAt(`http://127.0.0.1:${port}`),
        driver: null,
        session: null,
      };
      await use(native);
      // Teardown runs on the fixture's own timeout, after a test timeout too.
      // Each step is bounded and independent: a session that will not close
      // still lets the driver be reaped, and a driver that will not die still
      // lets the scratch store go.
      const failures: unknown[] = [];
      if (native.session !== null) {
        await native.webdriver('DELETE', `/session/${native.session}`, undefined, 5_000).catch(() => undefined);
      }
      if (native.driver !== null) await reap(native.driver).catch((err: unknown) => failures.push(err));
      await native.daemon.dispose().catch((err: unknown) => failures.push(err));
      if (failures.length > 0) throw new AggregateError(failures, 'tauri smoke teardown failed');
    },
    { timeout: TEARDOWN_MS },
  ],
});

test.skip(platform === 'darwin', 'tauri-driver has no macOS driver (WKWebView has no WebDriver)');

test('the real app launches against a scratch daemon and shows its task', async ({ native }) => {
  expect(existsSync(APP), `no app binary at ${APP}: run \`npx tauri build --no-bundle\` first`).toBe(true);
  const deadline = Date.now() + RUN_MS;
  const left = (budgetMs: number): number => Math.max(0, Math.min(budgetMs, deadline - Date.now()));
  const { daemon, webdriver } = native;

  daemon.cli(['add', TITLE]);
  await daemon.start();

  // The app inherits the driver's environment: TASQX_SOCK points it at the
  // scratch daemon (a bare pipe name on Windows, a socket path elsewhere),
  // and TASQX_DB is set too so nothing it might spawn reaches the real store.
  const args = env['NATIVE_DRIVER'] === undefined ? [] : ['--native-driver', env['NATIVE_DRIVER']];
  const driver = spawn(
    TAURI_DRIVER,
    ['--port', String(native.port), '--native-port', String(native.nativePort), ...args],
    {
      env: { ...daemon.env },
      stdio: ['ignore', 'inherit', 'inherit'],
    },
  );
  native.driver = driver;
  const exited = new Promise<never>((_, reject) => {
    driver.once('error', reject);
    driver.once('exit', (code) => reject(new Error(`tauri-driver exited with ${code}`)));
  });
  exited.catch(() => undefined);
  await Promise.race([
    exited,
    until(
      'tauri-driver to report ready',
      async () =>
        (await webdriver<{ ready?: boolean }>('GET', '/status', undefined, left(REQUEST_MS))).ready === true
          ? true
          : null,
      left(30_000),
    ),
  ]);

  const created = await webdriver<{ sessionId: string }>(
    'POST',
    '/session',
    { capabilities: { alwaysMatch: { browserName: 'wry', 'tauri:options': { application: resolve(APP) } } } },
    left(SESSION_MS),
  );
  native.session = created.sessionId;
  const text = (script: string) =>
    webdriver<string | null>(
      'POST',
      `/session/${created.sessionId}/execute/sync`,
      { script, args: [] },
      left(REQUEST_MS),
    );

  const status = await until(
    'the connection to go live',
    async () => {
      const value = await text(
        'const el = document.querySelector(\'[data-testid="connection-status"]\'); return el && el.textContent;',
      );
      return value === 'live' ? value : null;
    },
    left(60_000),
  );
  expect(status).toBe('live');

  await until(
    'the daemon task on the dashboard',
    async () => ((await text('return document.body.innerText;'))?.includes(TITLE) ? true : null),
    left(30_000),
  );
});
