import { ApiError } from '../api/envelope';
import type { Stale } from '../api/changes';

/** What a slot holds: its last answer survives a failure and a lost connection (D307's warm copy). */
export interface Read<T> {
  data: T | undefined;
  /** Whether `data` answers what the screen asks now. False on return to a screen, after another question, after a failure and offline, until an answer lands. */
  fresh: boolean;
  error: ApiError | null;
  /** When `data` was read, or null before a read succeeded (#127). */
  goodAt: number | null;
}

const NOTHING_YET: Read<never> = { data: undefined, fresh: false, error: null, goodAt: null };

/** A slot's read in flight, and the one to do after it. `asked`: whether what it brings is still wanted. */
interface Turn {
  queued: (() => Promise<unknown>) | null;
  asked: boolean;
  done: Promise<void>;
}

/**
 * The bounded reads a screen makes for itself (D328). A slot holds one answer,
 * so a screen left and come back to shows what it had while it reads again and
 * nothing piles up; while on screen it is re-read when an event makes its kind
 * stale.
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

  get<T>(slot: string): Read<T> {
    return (this.held.get(slot) as Read<T> | undefined) ?? NOTHING_YET;
  }

  /**
   * Fill `slot`: one read is in flight at a time and at most one waits behind
   * it, the last one asked for, so neither events that never pause nor a range
   * changed five times can pile reads up.
   */
  run<T>(slot: string, load: () => Promise<T>): Promise<void> {
    const turn = this.running.get(slot);
    if (turn !== undefined) {
      turn.queued = load;
      return turn.done;
    }
    const next: Turn = { queued: load, asked: true, done: Promise.resolve() };
    this.running.set(slot, next);
    next.done = this.take(slot, next);
    return next.done;
  }

  private async take(slot: string, turn: Turn): Promise<void> {
    while (turn.queued !== null) {
      const load = turn.queued;
      turn.queued = null;
      turn.asked = true;
      // A failure leaves the last answer standing, and no longer the daemon's last word.
      const landed = await load().then((data) => ({ data, fresh: true, error: null, goodAt: Date.now() }), (err: unknown) => ({ fresh: false, error: asApiError(err) }));
      if (turn.asked) this.put(slot, { ...this.get(slot), ...landed });
    }
    this.running.delete(slot);
  }

  /** The read that is out for `slot`, and the one waiting behind it, are over. */
  settled(slot: string): Promise<void> {
    return this.running.get(slot)?.done ?? Promise.resolve();
  }

  /** What is held no longer answers the question: the screen left, asks another one, was told to try again, or the daemon is gone. A read still on its way is finished before the next one starts, and lands nowhere. */
  drop(slot: string): void {
    const turn = this.running.get(slot);
    if (turn !== undefined) Object.assign(turn, { queued: null, asked: false });
    if (this.held.has(slot)) this.put(slot, { ...this.get(slot), fresh: false, error: null });
  }

  /** Another store is open (D336): nothing held is its answer, and no read on its way lands. */
  forget(): void {
    for (const slot of this.running.keys()) this.drop(slot);
    this.held.clear();
    for (const listener of [...this.listeners]) listener();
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

  private put(slot: string, value: Read<unknown>): void {
    this.held.set(slot, value);
    for (const listener of [...this.listeners]) listener();
  }
}

const asApiError = (err: unknown): ApiError => (err instanceof ApiError ? err : new ApiError('internal', err instanceof Error ? err.message : String(err)));
