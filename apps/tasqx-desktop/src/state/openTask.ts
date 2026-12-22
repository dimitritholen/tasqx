import type { ApiClient } from '../api/client';
import { ApiError, maybeSaved, toApiError } from '../api/envelope';
import type { Annotation, TaskDetail, TaskRow } from '../api/types';
import { oldest } from './annotations';
import type { EditDrafts } from './editDrafts';
import type { PaneFields, PaneHost } from './paneFields';
import { idle, landed } from './slice';
import type { DashboardState } from './store';

/**
 * The selected task: its reads, its writes and what was typed for it (D329).
 * Everything here goes by the task's uuid. A short id is what a person types
 * and reads; the daemon may give a freed one to another task, so it only ever
 * asks "which task has this number now".
 */

/**
 * How many annotations one `task.get` brings back. Without a limit the daemon
 * returns the whole history in one page (D63) and `annotations_next_offset` is
 * always null, so "Show older" would have nothing to show.
 */
export const ANNOTATIONS_PAGE = 20;

/** The key of what `press` sends, for its refusal. */
export const ACTIONS = 'actions';

/** What a write that destroys or replaces something was decided on. */
export interface Guard {
  /** The task whose revision the daemon compares. */
  id: string;
  rev: number;
  /** Whether a newer copy still holds what the reader saw: then the write goes ahead on it. */
  same: (now: TaskDetail) => boolean;
  /** Throws when the reader has taken it back: asked right before each time it is sent. */
  still?: () => void;
}

/** A guard on the part of `task` the reader was shown. */
export function guardOn(task: TaskDetail, seen: (task: TaskDetail) => string | undefined, still?: () => void): Guard {
  const shown = seen(task);
  return { id: task.id, rev: task._rev, same: (now) => shown !== undefined && seen(now) === shown, still };
}

/** A guard on all of `task`: whatever changed since it was read refuses the write, and only the reader sends it again (D353). */
export const guardOnAll = (task: TaskDetail): Guard => ({ id: task.id, rev: task._rev, same: () => false });

/**
 * A guard on how `row` stood where it was pressed: its status, and whose it is
 * (D368). Rows of a daemon that was asked without the claim say nothing of that.
 */
function guardOnStanding({ id, _rev: rev, status, claimed_by: claim }: TaskRow): Guard {
  return { id, rev, same: (now) => now.status === status && (claim === undefined || (now.claimed_by ?? null) === claim) };
}

/** What this needs of the store it is part of. */
export interface TaskHost extends PaneHost {
  client: () => ApiClient | null;
  /** Put a task's newest copy on the page, if it is on it. */
  patchRow: (task: TaskDetail) => void;
}

export class OpenTask {
  private reads = 0;
  /** The newest read that the pane has the answer of, or the one that asked for another task; an answer to an older one says nothing (D307, D350). */
  private paneRead = 0;
  /** The read that the pane says it is loading; 0 for none. A refresh is behind the screen, so never one. */
  private loader = 0;
  /** Every read before this one was of another store. */
  private dropped = 0;
  /** The newest read that answered, per task, for its row on the page. */
  private readonly rowRead = new Map<string, number>();
  private readonly copies = new Map<string, TaskDetail>();
  /** How far back "Show older" was asked to go, so that a refresh that overtakes it goes there too. */
  private asked = { task: '', size: 0 };

  constructor(
    private readonly host: TaskHost,
    private readonly fields: PaneFields,
    private readonly edits: EditDrafts,
  ) {}

  // --- Reads -----------------------------------------------------------------

  /** Another store is open (D336): no copy is of it, and no read on its way lands. */
  forget(): void {
    this.dropped = this.paneRead = ++this.reads;
    this.loader = 0;
    this.asked = { task: '', size: 0 };
    this.rowRead.clear();
    this.copies.clear();
  }

  /** The task the pane shows, unless the selection has moved on from it. */
  private open(): TaskDetail | null {
    const { route, selected } = this.host.read();
    return selected.data !== null && selected.data.short_id === route.sel ? selected.data : null;
  }

  /** Read one task by its uuid, for `select`. Throws what the daemon said. */
  find(id: string): Promise<TaskDetail> {
    return this.get(this.client(), id, []);
  }

  /** Show the very task that was found, under its number: asked for by that number it may be another one (D329). */
  select(task: TaskDetail): void {
    this.land(task, (this.paneRead = ++this.reads));
  }

  /** What the newest read of a task said. */
  newest(id: string): TaskDetail | undefined {
    return this.copies.get(id);
  }

  /** Read whichever task has the selected number now. */
  async loadByNumber(shortId: number | null): Promise<void> {
    const read = (this.paneRead = ++this.reads);
    this.loader = shortId === null ? 0 : read;
    if (shortId === null) return this.show(idle(null));
    this.show({ loading: true, error: null });
    try {
      const open = this.open();
      this.land(await this.get(this.client(), shortId, open?.annotations ?? []), read);
    } catch (err) {
      const error = toApiError(err);
      if (read !== this.loader) return;
      this.loader = 0;
      if (error.code !== 'not_found') return this.show({ loading: false, error });
      this.show({ ...idle(null), error });
      this.edits.numberGone(shortId);
    }
  }

  /**
   * Re-read one task for its row and, if it is the one open, the pane. Throws
   * what the daemon said. Any failure but "it is gone" says nothing of the
   * task: the copy stays, the connection has its own word for it, and a read
   * from before it still counts.
   */
  async refreshById(id: string): Promise<TaskDetail> {
    const client = this.client();
    const read = ++this.reads;
    const open = this.open();
    try {
      const task = await this.get(client, id, open?.id === id ? open.annotations : [], this.asked.task === id ? this.asked.size : 0);
      this.land(task, read);
      return task;
    } catch (err) {
      const error = toApiError(err);
      if (error.code === 'not_found') this.lost(id, read);
      throw error;
    }
  }

  /** `refreshById` where there is nobody to tell: after a write, after an event. */
  private reread(id: string): Promise<TaskDetail | null> {
    return this.refreshById(id).catch(() => null);
  }

  /**
   * Re-read the open task after an event that may have changed or removed it.
   * One that only left the list still answers and stays open; one that no
   * longer exists is said to be gone (D307).
   */
  async refresh(): Promise<void> {
    const open = this.open();
    if (open !== null) await this.reread(open.id);
    else await this.loadByNumber(this.host.read().route.sel);
  }

  /** One more page of annotations. */
  async loadOlder(): Promise<void> {
    const open = this.open();
    if (open === null || open.annotations_next_offset === null) return;
    const read = (this.loader = ++this.reads);
    this.asked = { task: open.id, size: open.annotations.length + ANNOTATIONS_PAGE };
    this.show({ loading: true, error: null });
    try {
      this.land(await this.get(this.client(), open.id, open.annotations, this.asked.size), read);
    } catch (err) {
      if (toApiError(err).code === 'not_found') return this.lost(open.id, read);
      if (read !== this.loader) return;
      this.loader = 0;
      this.show({ loading: false, error: toApiError(err) });
    }
  }

  /**
   * The one `task.get` the pane makes. It reaches back at least as far as the
   * annotations already loaded: a refresh must not fold away the older ones
   * someone is reading, and a new one must not push the last of them out.
   */
  private async get(client: ApiClient, ref: number | string, loaded: Annotation[], limit = 0): Promise<TaskDetail> {
    const reach = oldest(loaded);
    for (let size = Math.max(ANNOTATIONS_PAGE, loaded.length, limit); ; size += ANNOTATIONS_PAGE) {
      const task = await client.request<TaskDetail>('task.get', { ref, annotations_limit: size });
      const least = oldest(task.annotations);
      if (task.annotations_next_offset === null || reach === undefined || least === undefined || least <= reach) return task;
    }
  }

  private land(task: TaskDetail, read: number): void {
    if (read < this.dropped) return;
    if ((this.rowRead.get(task.id) ?? 0) <= read) {
      this.rowRead.set(task.id, read);
      this.copies.set(task.id, task);
      this.host.patchRow(task);
      this.edits.read(task);
    }
    if (read < this.paneRead) return;
    const { sel } = this.host.read().route;
    if (task.short_id === sel) {
      this.paneRead = read;
      if (this.loader <= read) this.loader = 0;
      this.show({ ...landed(task), loading: this.loader !== 0 });
    } else if (this.open()?.id === task.id) {
      // It was given another number: the selected one names something else now, or nothing.
      void this.loadByNumber(sel);
    }
  }

  /**
   * The task is gone, if no newer read of it says otherwise. Its number may be
   * another task's by now, so the pane asks.
   */
  private lost(id: string, read: number): void {
    if (read < this.dropped || (this.rowRead.get(id) ?? 0) > read) return;
    this.rowRead.set(id, read);
    this.edits.gone(id);
    if (read >= this.paneRead && this.open()?.id === id) void this.loadByNumber(this.host.read().route.sel);
  }

  private show(patch: Partial<DashboardState['selected']>): void {
    this.host.set({ selected: { ...this.host.read().selected, ...patch } });
  }

  // --- Writes ----------------------------------------------------------------

  /**
   * The one way a task is written to: `params` name their target themselves,
   * by uuid, and `id` is the task read again afterwards. Throws what the
   * daemon said of the write; a failed re-read is not a failed write, and said
   * as one it would be sent again (D329).
   *
   * With a `guard` the daemon compares the revision in the transaction that
   * writes, so what changed after the reader decided refuses the write. The
   * revision is the whole task's: when a newer copy still holds what the
   * reader saw, it goes ahead on that one. A daemon that takes no
   * `expected_rev` cannot refuse, so there the task is read just before; what
   * lands between that read and the write is not seen.
   */
  async write<T = unknown>(id: string, method: string, params: Record<string, unknown>, guard?: Guard): Promise<T> {
    const client = this.client();
    const compared = guard !== undefined && client.supportsParam(method, 'expected_rev');
    let rev = guard?.rev ?? 0;
    if (guard !== undefined && !compared) {
      const now = await this.fields.comparing(id, () => this.refreshById(guard.id));
      if (now._rev !== rev && !guard.same(now)) throw new ApiError('conflict', 'it changed since it was read');
    }
    for (;;) {
      guard?.still?.();
      try {
        const result = await client.request<T>(method, compared ? { ...params, expected_rev: rev } : params);
        this.fields.acknowledge(id);
        await this.reread(id);
        return result;
      } catch (err) {
        // No answer is said now: the read may get none either.
        if (maybeSaved(toApiError(err))) {
          void this.reread(guard?.id ?? id);
          throw err;
        }
        // The pane catches up after a refusal too: `not_found` and `conflict` mean it is behind.
        // Only a conflict may be sent again, so only that waits for the read; refused is answered.
        const retry = compared && toApiError(err).code === 'conflict';
        const now = retry ? await this.reread(guard.id) : (void this.reread(guard?.id ?? id), null);
        if (guard !== undefined && guard.id !== id) void this.reread(id);
        if (!retry || now === null || now._rev <= rev || !guard.same(now)) throw err;
        rev = now._rev;
      }
    }
  }

  /** Start, stop, done or reopen, on `row` as the pane, a list or the running card shows it: one of them at a time. */
  press(row: TaskRow, method: string): Promise<boolean> {
    const { id } = row;
    return this.fields.submitOnce(id, ACTIONS, async () => void (await this.write(id, method, { ref: id }, guardOnStanding(row))));
  }

  /** `task.add`; the caller selects the new task, events bring it onto the page. */
  create(fields: Record<string, unknown>): Promise<{ short_id: number }> {
    return this.client().request<{ short_id: number }>('task.add', fields);
  }

  private client(): ApiClient {
    const client = this.host.client();
    if (client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return client;
  }
}
