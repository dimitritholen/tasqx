import { ApiError } from '../api/envelope';
import type { Stale } from '../api/changes';

/** What a read holds: its last answer survives a failure and a lost connection (D307's warm copy). */
export interface Read<T> {
  data: T | undefined;
  loading: boolean;
  error: ApiError | null;
}

const NOTHING_YET: Read<never> = { data: undefined, loading: true, error: null };

/**
 * The bounded reads a screen makes for itself (D328): kept by key, so a screen
 * left and come back to shows what it had while it reads again, and re-read
 * while on screen when an event makes their kind stale.
 */
export class LiveReads {
  private readonly held = new Map<string, Read<unknown>>();
  private readonly newest = new Map<string, number>();
  private readonly watched = new Set<{ kind: Stale; rerun: () => void }>();
  private readonly listeners = new Set<() => void>();

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  get<T>(key: string): Read<T> {
    return (this.held.get(key) as Read<T> | undefined) ?? NOTHING_YET;
  }

  /** `asked`: the user pressed Try again, so it shows as loading whatever is held. */
  async run<T>(key: string, load: () => Promise<T>, asked = false): Promise<void> {
    const seq = (this.newest.get(key) ?? 0) + 1;
    this.newest.set(key, seq);
    if (asked) this.put(key, { ...this.get(key), loading: true, error: null });
    let next: Read<unknown>;
    try {
      next = { data: await load(), loading: false, error: null };
    } catch (err) {
      const error = err instanceof ApiError ? err : new ApiError('internal', err instanceof Error ? err.message : String(err));
      next = { data: this.get(key).data, loading: false, error };
    }
    // Only the newest read lands (D307).
    if (this.newest.get(key) === seq) this.put(key, next);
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
