import { ApiError } from '../api/envelope';
import type { Stale } from '../api/changes';

/** What a read holds: its last answer survives a failure and a lost connection (D307's warm copy). */
export interface Read<T> {
  data: T | undefined;
  loading: boolean;
  error: ApiError | null;
  /** The screen left since this was read, so it may be older than what else is known. */
  left?: true;
}

const NOTHING_YET: Read<never> = { data: undefined, loading: true, error: null };

/** A key's read in flight, and the one to do after it. */
interface Turn {
  queued: (() => Promise<unknown>) | null;
  done: Promise<void>;
}

/**
 * The bounded reads a screen makes for itself (D328): kept by key, so a screen
 * left and come back to shows what it had while it reads again, and re-read
 * while on screen when an event makes their kind stale.
 */
export class LiveReads {
  private readonly held = new Map<string, Read<unknown>>();
  private readonly running = new Map<string, Turn>();
  private readonly watched = new Set<{ kind: Stale; rerun: () => void }>();
  private readonly listeners = new Set<() => void>();

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  get<T>(key: string): Read<T> {
    return (this.held.get(key) as Read<T> | undefined) ?? NOTHING_YET;
  }

  /**
   * Read `key` again: one read is in flight at a time and at most one waits
   * behind it, so events that never pause cannot pile reads up. `asked`: the
   * user pressed Try again, so it shows as loading whatever is held.
   */
  run<T>(key: string, load: () => Promise<T>, asked = false): Promise<void> {
    if (asked) this.put(key, { ...this.get(key), loading: true, error: null });
    const turn = this.running.get(key);
    if (turn !== undefined) {
      turn.queued = load;
      return turn.done;
    }
    const next: Turn = { queued: load, done: Promise.resolve() };
    this.running.set(key, next);
    next.done = this.take(key, next);
    return next.done;
  }

  private async take(key: string, turn: Turn): Promise<void> {
    while (turn.queued !== null) {
      const load = turn.queued;
      turn.queued = null;
      let read: Read<unknown>;
      try {
        read = { data: await load(), loading: false, error: null };
      } catch (err) {
        const error = err instanceof ApiError ? err : new ApiError('internal', err instanceof Error ? err.message : String(err));
        read = { ...this.get(key), loading: false, error };
      }
      if (this.running.get(key) !== turn) return;
      this.put(key, read);
    }
    this.running.delete(key);
  }

  /** The screen left, or the daemon did: an answer still on its way lands nowhere. */
  drop(key: string): void {
    this.running.delete(key);
    const held = this.held.get(key);
    if (held?.data !== undefined && held.left !== true) this.put(key, { ...held, left: true });
  }

  /** Hold what another read brought along. */
  keep(key: string, data: unknown): void {
    this.put(key, { data, loading: false, error: null });
  }

  /** Re-run `rerun` on every event that makes `kind` stale, until the result is called. */
  watch(kind: Stale, rerun: () => void): () => void {
    const entry = { kind, rerun };
    this.watched.add(entry);
    return () => this.watched.delete(entry);
  }

  stale(kind: Stale): void {
    for (const entry of [...this.watched]) if (entry.kind === kind) entry.rerun();
  }

  private put(key: string, value: Read<unknown>): void {
    this.held.set(key, value);
    for (const listener of [...this.listeners]) listener();
  }
}
