import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { delimiter, dirname, join, resolve } from 'node:path';
// Imported rather than taken off the globals: `types` in tsconfig.json
// deliberately does not carry "node", so app code cannot reach them.
import { env as processEnv, platform } from 'node:process';
import { fileURLToPath } from 'node:url';

import { NodeSocketTransport } from './nodeTransport';
import { removeScratch, scratchFolder } from './scratchFolder';

/**
 * A real `tasqx daemon` on a store in a temp directory that nothing else can
 * see, for the tests that must talk to the real thing. Tests only.
 *
 * Every child it starts carries TASQX_DB, TASQX_SOCK and TASQX_CONFIG_DIR
 * pointing into the temp directory, so neither the daemon nor a CLI call can
 * reach the developer's own store, the default socket or the developer's
 * config (token attribution, an OTLP port). The programs of this build come
 * first on its PATH, before any that is installed. An inherited TASQX_NOW is dropped:
 * a daemon refuses to serve a pinned clock, and a test that wants one passes
 * it per call.
 */

const HERE = fileURLToPath(import.meta.url);
export const REPO_ROOT = resolve(HERE, '../../../../..');
export const BIN = join(REPO_ROOT, 'target', 'debug', platform === 'win32' ? 'tasqx.exe' : 'tasqx');

export async function until(what: string, ready: () => boolean, budgetMs: number): Promise<void> {
  const deadline = Date.now() + budgetMs;
  while (!ready()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((done) => setTimeout(done, 50));
  }
}

/** The connector for a folder. `tasqx` finds it because {@link pathOfThisBuild} has its folder first. */
const FOLDER_BIN = BIN.replace(/tasqx(?=(\.exe)?$)/, 'tasqx-remote-dir');

export function ensureBinary(): void {
  if (!existsSync(BIN) || !existsSync(FOLDER_BIN)) {
    execFileSync('cargo', ['build', '-p', 'tasqx-cli', '-p', 'tasqx-remote-dir'], { cwd: REPO_ROOT, stdio: 'inherit' });
  }
  for (const bin of [BIN, FOLDER_BIN]) if (!existsSync(bin)) throw new Error(`nothing at ${bin}: build tasqx-cli and tasqx-remote-dir first`);
}

/**
 * The PATH with the built programs first. A setup looks for its connector there
 * and nowhere else, so without this it finds an installed one, or none.
 */
function pathOfThisBuild(): string {
  const inherited = Object.entries(processEnv).find(([key]) => (platform === 'win32' ? key.toUpperCase() : key) === 'PATH')?.[1];
  return [dirname(BIN), ...(inherited ? [inherited] : [])].join(delimiter);
}

export class ScratchDaemon {
  readonly scratch: string;
  readonly db: string;
  /** What the daemon is told to bind: a socket path, or a Windows pipe NAME. */
  readonly socketArg: string;
  /** What `net.createConnection` is given, which on Windows is the pipe's path. */
  readonly socketAddress: string;
  readonly env: Record<string, string | undefined>;
  private child: ChildProcess | null = null;

  constructor() {
    ensureBinary();
    this.scratch = scratchFolder();
    this.db = join(this.scratch, 'tasks.db');
    // Windows has no socket file: the daemon takes a bare pipe name (anything
    // path-shaped gets sanitized and hashed, so the test could not name it) and
    // Node connects to it under \\.\pipe\.
    const pipe = `tasqx-desktop-${randomUUID().slice(0, 8)}`;
    this.socketArg = platform === 'win32' ? pipe : join(this.scratch, 'd.sock');
    this.socketAddress = platform === 'win32' ? `\\\\.\\pipe\\${pipe}` : this.socketArg;
    const own = { TASQX_DB: this.db, TASQX_SOCK: this.socketArg, TASQX_CONFIG_DIR: this.scratch, PATH: pathOfThisBuild() };
    // By name in any case: Windows env names are case-insensitive, so an
    // inherited `tasqx_now`, `Tasqx_Db` or `Path` would reach the child as the real
    // thing, and beside one of ours it is a coin toss which one wins.
    const replaced = new Set(['TASQX_NOW', ...Object.keys(own)]);
    const inherited = Object.fromEntries(
      Object.entries(processEnv).filter(([key]) => !replaced.has(key.toUpperCase())),
    );
    this.env = { ...inherited, ...own };
  }

  /** A one-shot CLI call, in-process against the scratch store — never the real one. */
  cli(args: string[], options: { db?: string; input?: string; env?: Record<string, string> } = {}): string {
    const env = { ...this.env, ...options.env, ...(options.db === undefined ? {} : { TASQX_DB: options.db }) };
    return execFileSync(BIN, ['--no-daemon', ...args], { env, encoding: 'utf8', input: options.input });
  }

  /** The same, not waited for: it resolves once the call has ended well. */
  async spawn(args: string[]): Promise<void> {
    const child = spawn(BIN, ['--no-daemon', ...args], { env: this.env, stdio: 'ignore' });
    const [code] = (await once(child, 'exit')) as [number | null];
    if (code !== 0) throw new Error(`tasqx ${args.join(' ')} exited with ${code}`);
  }

  /** Set this store up to sync through `folder`, with the passphrase that every scratch store has. */
  syncThrough(folder: string): void {
    this.cli(['sync', 'setup', 'dir', '--set', `path=${folder}`], { env: { TASQX_SYNC_PASSPHRASE: 'a scratch passphrase' } });
  }

  get running(): boolean {
    return this.child !== null && this.child.exitCode === null && this.child.signalCode === null;
  }

  async start(): Promise<void> {
    this.child = spawn(BIN, ['--socket', this.socketArg, 'daemon', '--db', this.db], {
      env: this.env,
      stdio: ['ignore', 'ignore', 'pipe'],
    });
    await this.waitForListener(20_000);
  }

  /** Stop THIS daemon, by its own process handle; nothing is killed by name. */
  async stop(): Promise<void> {
    const child = this.child;
    if (child === null || !this.running) return;
    const exited = once(child, 'exit');
    child.kill('SIGTERM');
    // Windows still holds tasks.db open until the process is actually gone, so
    // whatever comes next has to wait for it — but bounded, so a daemon that
    // ignores SIGTERM can never hang teardown.
    const timedOut = await Promise.race([
      exited.then(() => false),
      new Promise<boolean>((done) => setTimeout(() => done(true), 5_000)),
    ]);
    if (timedOut) {
      child.kill('SIGKILL');
      await exited;
    }
  }

  async dispose(): Promise<void> {
    await this.stop();
    removeScratch(this.scratch);
  }

  /** Up means a connection actually completes — a socket file can exist unbound. */
  private async waitForListener(budgetMs: number): Promise<void> {
    const deadline = Date.now() + budgetMs;
    for (;;) {
      const probe = new NodeSocketTransport(this.socketAddress);
      try {
        await probe.connect();
        await probe.close();
        return;
      } catch {
        // Not accepting yet.
      }
      if (Date.now() > deadline) {
        throw new Error(
          `daemon never listened on ${this.socketAddress} (exited: ${this.child?.exitCode ?? 'no'})`,
        );
      }
      await new Promise((done) => setTimeout(done, 100));
    }
  }
}
