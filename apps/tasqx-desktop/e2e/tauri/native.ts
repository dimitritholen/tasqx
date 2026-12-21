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
 * The real Tasqx Desktop binary, launched through tauri-driver against a
 * scratch daemon, for the smoke tests beside this file.
 *
 * WebDriver is spoken over plain HTTP here (W3C endpoints), so the smoke adds
 * no client library. tauri-driver proxies to msedgedriver on Windows and
 * WebKitWebDriver on Linux; macOS has neither, so these tests skip there.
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

export async function until<T>(what: string, read: () => Promise<T | null>, budgetMs: number): Promise<T> {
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
export interface Native {
  daemon: ScratchDaemon;
  port: number;
  nativePort: number;
  webdriver: WebDriver;
  driver: ChildProcess | null;
  session: string | null;
}

export const test = base.extend<{ native: Native }>({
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

/** The app of one test, up and connected. */
export interface RunningApp {
  /** Runs `script` in the page and answers what it returns. */
  run: <T>(script: string, ...args: unknown[]) => Promise<T>;
  /** A session command of the WebDriver protocol. */
  command: <T>(method: string, path: string, body?: unknown) => Promise<T>;
  /** What is left of `budgetMs` within the run's own deadline. */
  left: (budgetMs: number) => number;
}

/** Starts tauri-driver and resolves once it answers; it fails as soon as the driver exits. */
async function startDriver(native: Native, left: RunningApp['left']): Promise<void> {
  // The app inherits the driver's environment: TASQX_SOCK points it at the
  // scratch daemon (a bare pipe name on Windows, a socket path elsewhere),
  // and TASQX_DB is set too so nothing it might spawn reaches the real store.
  const args = env['NATIVE_DRIVER'] === undefined ? [] : ['--native-driver', env['NATIVE_DRIVER']];
  const ports = ['--port', String(native.port), '--native-port', String(native.nativePort)];
  const driver = spawn(TAURI_DRIVER, [...ports, ...args], { env: { ...native.daemon.env }, stdio: ['ignore', 'inherit', 'inherit'] });
  native.driver = driver;
  const exited = new Promise<never>((_, reject) => {
    driver.once('error', reject);
    driver.once('exit', (code) => reject(new Error(`tauri-driver exited with ${code}`)));
  });
  exited.catch(() => undefined);
  const ready = async () =>
    (await native.webdriver<{ ready?: boolean }>('GET', '/status', undefined, left(REQUEST_MS))).ready === true ? true : null;
  await Promise.race([exited, until('tauri-driver to report ready', ready, left(30_000))]);
}

/** Launches the app and waits until it is live on the scratch daemon, which has to run already. */
export async function launch(native: Native): Promise<RunningApp> {
  expect(existsSync(APP), `no app binary at ${APP}: run \`npx tauri build --no-bundle\` first`).toBe(true);
  const deadline = Date.now() + RUN_MS;
  const left = (budgetMs: number): number => Math.max(0, Math.min(budgetMs, deadline - Date.now()));
  await startDriver(native, left);
  const capabilities = { alwaysMatch: { browserName: 'wry', 'tauri:options': { application: resolve(APP) } } };
  const { sessionId } = await native.webdriver<{ sessionId: string }>('POST', '/session', { capabilities }, left(SESSION_MS));
  native.session = sessionId;
  const command: RunningApp['command'] = (method, path, body) =>
    native.webdriver(method, `/session/${sessionId}${path}`, body, left(REQUEST_MS));
  const run: RunningApp['run'] = (script, ...args) => command('POST', '/execute/sync', { script, args });
  const status = 'const el = document.querySelector(\'[data-testid="connection-status"]\'); return el && el.textContent;';
  await until('the connection to go live', async () => ((await run(status)) === 'live' ? true : null), left(60_000));
  return { run, command, left };
}
