import { test, expect, type Page } from '@playwright/test';
import { randomUUID } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { preview, type PreviewServer } from 'vite';

import { ScratchDaemon } from '../src/test/scratchDaemon';
import { daemonBridge } from '../vite-plugins/daemonBridge';

/**
 * One spec file's world: a real `tasqx daemon` on a scratch store and socket
 * (src/test/scratchDaemon.ts, the same one the Vitest integration test runs),
 * and a `vite preview` of the built app whose bridge (vite-plugins/
 * daemonBridge.ts) reaches that daemon and no other. Nothing here can touch
 * the developer's own store or the default socket.
 *
 * Selectors in the specs are roles, labels and test ids, never classes or
 * layout, so a restyle does not break them.
 */

export const APP_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '..');

export class ScratchApp {
  private constructor(
    readonly daemon: ScratchDaemon,
    private server: PreviewServer,
    readonly url: string,
  ) {}

  static async start(seed?: (app: Seeder) => void): Promise<ScratchApp> {
    const daemon = new ScratchDaemon();
    let server: PreviewServer | null = null;
    try {
      seed?.(new Seeder(daemon));
      await daemon.start();
      server = await preview({
        configFile: false,
        root: APP_DIR,
        logLevel: 'silent',
        plugins: [daemonBridge(daemon.socketAddress)],
        // Port 0: the OS picks, so parallel files never race for one.
        preview: { host: '127.0.0.1', port: 0, strictPort: true, open: false },
      });
      const url = server.resolvedUrls?.local[0];
      if (url === undefined) throw new Error('vite preview reported no local URL');
      return new ScratchApp(daemon, server, url);
    } catch (err) {
      await teardown(daemon, server).catch(() => undefined);
      throw err;
    }
  }

  /** A one-shot CLI call against this file's store, in-process. */
  cli(...args: string[]): string {
    return this.daemon.cli(args);
  }

  syncThrough(folder: string): void {
    this.daemon.syncThrough(folder);
  }

  /** The same, as the JSON API result. */
  json<T = unknown>(...args: string[]): T {
    return JSON.parse(this.daemon.cli(['--json', ...args])) as T;
  }

  /** Open the app on `hash` and wait for the connection to be live. */
  async open(page: Page, hash = '#/dashboard'): Promise<void> {
    await page.goto(`${this.url}${hash}`);
    await expect(page.getByTestId('connection-status')).toHaveText('live');
  }

  async stopDaemon(): Promise<void> {
    await this.daemon.stop();
  }

  async restartDaemon(): Promise<void> {
    await this.daemon.start();
  }

  async dispose(): Promise<void> {
    await teardown(this.daemon, this.server);
  }
}

/** Rejects after `ms`, so no teardown step can hang the run. */
function bounded(what: string, work: Promise<void>, ms: number): Promise<void> {
  let timer: NodeJS.Timeout | undefined;
  const timeout = new Promise<never>((_, fail) => {
    timer = setTimeout(() => fail(new Error(`${what} did not finish in ${ms} ms`)), ms);
  });
  return Promise.race([work, timeout]).finally(() => clearTimeout(timer));
}

/**
 * Stops the preview listening, then ends the connections still open: an
 * event stream never ends on its own, and `close` alone waits for it.
 */
function closePreview(server: PreviewServer): Promise<void> {
  const http = server.httpServer;
  const closed = new Promise<void>((done) => http.close(() => done()));
  if ('closeAllConnections' in http) http.closeAllConnections();
  return closed;
}

/**
 * Closes the preview and disposes the daemon independently, each bounded: a
 * preview that stalls on a connection nothing ends still lets the daemon stop
 * and its store go, and the other way round.
 */
async function teardown(daemon: ScratchDaemon, server: PreviewServer | null): Promise<void> {
  const results = await Promise.allSettled([
    server === null
      ? Promise.resolve()
      : bounded('closing the vite preview', closePreview(server), 5_000),
    bounded('disposing the scratch daemon', daemon.dispose(), 15_000),
  ]);
  const failures = results.flatMap((r) => (r.status === 'rejected' ? [r.reason as unknown] : []));
  if (failures.length > 0) throw new AggregateError(failures, 'scratch app teardown failed');
}

/** Seeding runs before the daemon starts, straight into the scratch store. */
export class Seeder {
  constructor(private readonly daemon: ScratchDaemon) {}

  cli(...args: string[]): string {
    return this.daemon.cli(args);
  }

  syncThrough(folder: string): void {
    this.daemon.syncThrough(folder);
  }

  /** A write stamped `daysAgo` days back (TASQX_NOW), for anything that reads history. */
  cliAt(daysAgo: number, ...args: string[]): string {
    const now = new Date(Date.now() - daysAgo * 86_400_000).toISOString();
    return this.daemon.cli(args, { env: { TASQX_NOW: now } });
  }

  /** The same for a call that only the JSON API has. */
  callAt(daysAgo: number, method: string, params: Record<string, unknown>): void {
    const now = new Date(Date.now() - daysAgo * 86_400_000).toISOString();
    this.daemon.cli(['api'], { env: { TASQX_NOW: now }, input: JSON.stringify({ tasqx: '1', id: 'seed', method, params }) });
  }

  /**
   * Many tasks in one `tasqx import`, where one `tasqx add` each would cost
   * half a second apiece: `template` is added the slow way and exported, and
   * each title becomes a copy of it under a fresh id and the next short id.
   */
  bulk(template: string[], titles: string[]): void {
    this.cli('add', ...template);
    const exported = JSON.parse(this.cli('export')) as { tasks: { short_id: number }[] };
    const last = exported.tasks.at(-1);
    if (last === undefined) throw new Error('the template task was not exported');
    const tasks = titles.map((title, at) => ({ ...last, id: randomUUID(), short_id: last.short_id + at + 1, title }));
    const file = join(this.daemon.scratch, `bulk-${randomUUID()}.json`);
    writeFileSync(file, JSON.stringify(tasks));
    this.cli('import', file);
  }
}

/**
 * Registers this file's scratch app: started before its first test, torn down
 * after its last. Tests in one file share it, so each makes its own data.
 */
export function scratchApp(seed?: (app: Seeder) => void): { readonly app: ScratchApp } {
  let current: ScratchApp | null = null;
  test.beforeAll(async () => {
    current = await ScratchApp.start(seed);
  });
  test.afterAll(async () => {
    await current?.dispose();
    current = null;
  });
  // Hermetic: the page may reach this file's preview server and nothing else
  // (the update check, were it switched on, would otherwise ask GitHub).
  test.beforeEach(async ({ context }) => {
    await context.route(
      (url) => url.hostname !== '127.0.0.1',
      (route) => route.abort('blockedbyclient'),
    );
  });
  return {
    get app(): ScratchApp {
      if (current === null) throw new Error('the scratch app is not running');
      return current;
    },
  };
}

/**
 * Resolves once the page has sent `count` more requests for `method` through
 * the bridge. A write's own reload and the reload its pushed event schedules
 * are two; waiting for both is how a test lets the app settle without a sleep.
 */
export function sent(page: Page, method: string, count: number): Promise<void> {
  let seen = 0;
  return new Promise((done) => {
    const watch = (request: import('@playwright/test').Request): void => {
      if (!request.url().includes('/__tasqx/send')) return;
      const body = request.postData() ?? '';
      if (!body.includes(`"method":"${method}"`)) return;
      seen += 1;
      if (seen >= count) {
        page.off('request', watch);
        done();
      }
    };
    page.on('request', watch);
  });
}

/**
 * Holds the requests for `method` until they are let go; `count` is how many
 * it has, for a test to see that it has one at all. By the path: the bridge
 * puts the session in the query, and a glob takes the `?` for a pattern.
 */
export async function hold(page: Page, method: string): Promise<{ count: number; release: () => void }> {
  let release = (): void => {};
  const held = new Promise<void>((done) => (release = done));
  const calls = { count: 0, release };
  await page.route((url) => url.pathname === '/__tasqx/send', async (route) => {
    if (!(route.request().postData() ?? '').includes(`"method":"${method}"`)) return route.fallback();
    calls.count += 1;
    await held;
    return route.continue();
  });
  return calls;
}

type FramesWindow = Window & { __tasqxFrames?: string[] };

/**
 * Records every frame the page's event stream delivers, from before the app
 * loads, so a test can wait for a daemon push itself instead of sleeping.
 * Call it before `open`.
 */
export async function recordFrames(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const frames: string[] = [];
    (window as FramesWindow).__tasqxFrames = frames;
    const Native = window.EventSource;
    window.EventSource = class extends Native {
      constructor(url: string | URL, init?: EventSourceInit) {
        super(url, init);
        this.addEventListener('message', (event: MessageEvent<string>) => frames.push(event.data));
      }
    };
  });
}

/** How many recorded frames so far contain `needle`. */
export function framesWith(page: Page, needle: string): Promise<number> {
  return page.evaluate(
    (n) => ((window as FramesWindow).__tasqxFrames ?? []).filter((f) => f.includes(n)).length,
    needle,
  );
}

/** Resolves once more than `seen` recorded frames contain `needle`. */
export async function frameArrived(page: Page, needle: string, seen: number): Promise<void> {
  await expect.poll(() => framesWith(page, needle)).toBeGreaterThan(seen);
}

/** The shell's inspector column. */
export function inspector(page: Page) {
  return page.getByRole('complementary', { name: 'Inspector' });
}

export { expect, test };

/** Make a task through the New task form; it opens in the inspector. */
export async function create(page: Page, title: string, fields: { project?: string; priority?: string } = {}): Promise<void> {
  await page.getByRole('button', { name: 'New task' }).click();
  const form = page.getByRole('form', { name: 'New task' });
  await form.getByLabel('Title').fill(title);
  if (fields.project !== undefined) await form.getByLabel('Project').selectOption(fields.project);
  if (fields.priority !== undefined) await form.getByLabel('Priority').selectOption(fields.priority);
  await form.getByRole('button', { name: 'Create' }).click();
  await expect(form).toBeHidden();
  await expect(inspector(page).getByRole('heading', { level: 2, name: title })).toBeVisible();
}

/** The short id the inspector shows, e.g. 58. */
export async function shownId(page: Page): Promise<string> {
  const text = await inspector(page).getByText(/^#\d+$/).first().textContent();
  return (text ?? '').replace('#', '');
}
