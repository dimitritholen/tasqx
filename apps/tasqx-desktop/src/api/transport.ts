import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

import { ApiError } from './envelope';

/** The daemon that a connect reached. */
export interface Connected {
  socket: string;
  /** It runs as the user of this app. Only such a one may be sent a secret (D383). */
  sameUser: boolean;
}

/**
 * The line pipe. Everything above it speaks frames; everything below it is the
 * Tauri host's socket (apps/tasqx-desktop/src-tauri/src/connection.rs). Tests use
 * FakeTransport, so no unit test ever opens a socket.
 */
export interface Transport {
  connect(): Promise<Connected>;
  send(line: string): Promise<void>;
  onLine(cb: (line: string) => void): () => void;
  onClose(cb: (reason: string) => void): () => void;
  close(): Promise<void>;
}

const EVENT_LINE = 'tasqx://line';
const EVENT_CLOSED = 'tasqx://closed';

/** The marker string the host returns when there is no connection to write to. */
const TRANSPORT_UNAVAILABLE = 'transport_unavailable';

/** The prefix of the host's connect error when nothing listens on the address. */
const DAEMON_NOT_RUNNING = 'daemon_not_running: ';

/**
 * Tauri rejects with the command's error string; keep it, only retype it. No
 * daemon on the address becomes a typed error carrying that address, so the
 * app can name it (D303).
 */
function hostError(err: unknown): Error {
  const message = typeof err === 'string' ? err : err instanceof Error ? err.message : String(err);
  if (message === TRANSPORT_UNAVAILABLE) return new ApiError('transport_unavailable', message);
  if (message.startsWith(DAEMON_NOT_RUNNING)) {
    const socket = message.slice(DAEMON_NOT_RUNNING.length);
    return new ApiError('daemon_not_running', `no tasqx daemon at ${socket}`, { socket });
  }
  return new Error(message);
}

/**
 * The host tags every event with the connection it belongs to, the number
 * `daemon_reserve` handed out (DESIGN.md D293): a replaced connection's
 * threads can still emit after the replacement is up, and only the current
 * connection's events are delivered.
 */
interface LineEvent {
  attempt: number;
  line: string;
}
interface ClosedEvent {
  attempt: number;
  reason: string;
}

/** What a connect overtaken by a later connect or close rejects with. */
const SUPERSEDED = 'connect superseded';

function fanOut<T>(listeners: Set<(value: T) => void>, value: T): void {
  for (const listener of [...listeners]) listener(value);
}

/** The address the host would connect to; only the Tauri host knows it. */
export async function defaultSocket(): Promise<string> {
  return invoke<string>('daemon_default_socket');
}

export class TauriTransport implements Transport {
  private readonly lineListeners = new Set<(line: string) => void>();
  private readonly closeListeners = new Set<(reason: string) => void>();
  private unlisten: UnlistenFn[] = [];
  /** The host connection whose events are delivered; null when none is. */
  private attempt: number | null = null;
  /**
   * Bumped, synchronously, by every `connect` and `close` call. A connect
   * whose epoch has moved on gives up at its next step and releases what it
   * took.
   */
  private epoch = 0;
  /** Connects and closes run one at a time, in the order they were called. */
  private lifecycle: Promise<unknown> = Promise.resolve();

  /** @param socket - an explicit address; empty means the host's default. */
  constructor(private readonly socket?: string) {}

  connect(): Promise<Connected> {
    const epoch = this.supersede();
    return this.inTurn(() => this.open(epoch));
  }

  async send(line: string): Promise<void> {
    try {
      await invoke('daemon_send', { line });
    } catch (err) {
      throw hostError(err);
    }
  }

  onLine(cb: (line: string) => void): () => void {
    this.lineListeners.add(cb);
    return () => this.lineListeners.delete(cb);
  }

  onClose(cb: (reason: string) => void): () => void {
    this.closeListeners.add(cb);
    return () => this.closeListeners.delete(cb);
  }

  close(): Promise<void> {
    this.supersede();
    return this.inTurn(async () => {
      await this.release(this.unlisten);
      try {
        await invoke('daemon_disconnect');
      } catch (err) {
        throw hostError(err);
      }
    });
  }

  /** Stop delivering the current connection's events, and outdate any connect in progress. */
  private supersede(): number {
    this.attempt = null;
    this.epoch += 1;
    return this.epoch;
  }

  private inTurn<T>(step: () => Promise<T>): Promise<T> {
    const run = this.lifecycle.then(step);
    this.lifecycle = run.catch(() => undefined);
    return run;
  }

  /**
   * One connect, in its turn. The host's reservation comes first: it is what
   * orders this connect against every other connect and disconnect on the host
   * side, and its number tags the events. Listen before connecting: the host's
   * reader thread starts inside `daemon_connect`, and a line emitted before the
   * listener exists is gone.
   */
  private async open(epoch: number): Promise<Connected> {
    await this.release(this.unlisten);
    const taken: UnlistenFn[] = [];
    const stillCurrent = () => {
      if (epoch !== this.epoch) throw new ApiError('transport_unavailable', SUPERSEDED);
    };
    try {
      stillCurrent();
      const attempt = await invoke<number>('daemon_reserve');
      stillCurrent();
      this.attempt = attempt;
      taken.push(
        await listen<LineEvent>(EVENT_LINE, (e) => {
          if (e.payload.attempt === this.attempt) fanOut(this.lineListeners, e.payload.line);
        }),
      );
      taken.push(
        await listen<ClosedEvent>(EVENT_CLOSED, (e) => {
          if (e.payload.attempt === this.attempt) fanOut(this.closeListeners, e.payload.reason);
        }),
      );
      stillCurrent();
      this.unlisten = taken;
      const info = await invoke<Connected>('daemon_connect', {
        socket: this.socket,
        attempt,
      });
      // A close or connect called meanwhile runs next and ends this
      // connection on the host; this one only reports that it lost.
      stillCurrent();
      return info;
    } catch (err) {
      // Connects run in turn, so no later one has set its attempt yet.
      this.attempt = null;
      await this.release(taken);
      throw err instanceof ApiError ? err : hostError(err);
    }
  }

  /** Unlisten `handles`, and forget them if they are the current ones. */
  private async release(handles: UnlistenFn[]): Promise<void> {
    if (this.unlisten === handles) this.unlisten = [];
    for (const off of handles.splice(0)) await off();
  }
}
