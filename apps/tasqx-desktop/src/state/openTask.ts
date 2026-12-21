import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { Annotation, TaskDetail } from '../api/types';
import { draftChanges, newDraft, type EditField, type TaskDraft } from './edit';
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

/** A task as text was typed for it: enough to say which one it was once it is gone. */
export interface TaskName {
  id: string;
  shortId: number;
  title: string;
}

/** What someone typed into one field of the pane. */
export interface PaneText {
  task: TaskName;
  /** Which field: `tag`, `note`, `evidence:<check>`. */
  kind: string;
  text: string;
  /** What the thing it edits said when they began. */
  base?: string;
  /** What it is about, in words, for when that is gone. */
  about?: string;
}

/** A write that is out, or the refusal the last one got. */
export interface PaneWrite {
  busy: boolean;
  error: ApiError | null;
}

export const paneKey = (task: string, kind: string): string => `${task}:${kind}`;

/** What a write that destroys or replaces something was decided on. */
export interface Guard {
  /** The task whose revision the daemon compares. */
  id: string;
  rev: number;
  /** Whether a newer copy still holds what the reader saw: then the write goes ahead on it. */
  same: (now: TaskDetail) => boolean;
}

/** A guard on the part of `task` the reader was shown. */
export function guardOn(task: TaskDetail, seen: (task: TaskDetail) => string | undefined): Guard {
  const shown = seen(task);
  return { id: task.id, rev: task._rev, same: (now) => shown !== undefined && seen(now) === shown };
}

/** The oldest annotation of a page; the daemon pages by the UUIDv7 `id` (D142). */
function oldest(annotations: Annotation[]): string | undefined {
  return annotations.reduce<string | undefined>((min, { id }) => (min === undefined || id < min ? id : min), undefined);
}

/** Known to be off this task, removed or moved. One that is only not loaded yet is neither. */
export function noteGone(task: TaskDetail, note: string): boolean {
  if (task.annotations.some(({ id }) => id === note)) return false;
  if (task.annotations_next_offset === null || task.annotations_removed.some(({ id }) => id === note)) return true;
  const reach = oldest(task.annotations);
  return reach !== undefined && reach < note;
}

/** What this needs of the store it is part of. */
export interface TaskHost {
  read: () => DashboardState;
  set: (patch: Partial<DashboardState>) => void;
  client: () => ApiClient | null;
  /** Put a task's newest copy on the page, if it is on it. */
  patchRow: (task: TaskDetail) => void;
}

export class OpenTask {
  private reads = 0;
  /** The newest read made for the pane; an answer to an older one says nothing (D307). */
  private paneRead = 0;
  /** The same per task, for its row on the page. */
  private readonly rowRead = new Map<string, number>();
  /** How far back "Show older" was asked to go, so that a refresh that overtakes it goes there too. */
  private asked = { task: '', size: 0 };

  constructor(private readonly host: TaskHost) {}

  // --- Reads -----------------------------------------------------------------

  /** The task the pane shows, unless the selection has moved on from it. */
  private open(): TaskDetail | null {
    const { route, selected } = this.host.read();
    return selected.data !== null && selected.data.short_id === route.sel ? selected.data : null;
  }

  /** Read whichever task has the selected number now. */
  async load(shortId: number | null): Promise<void> {
    const read = (this.paneRead = ++this.reads);
    if (shortId === null) return this.show({ data: null, loading: false, error: null });
    this.show({ loading: true, error: null });
    try {
      const open = this.open();
      this.land(await this.get(this.client(), shortId, open?.annotations ?? []), read);
    } catch (err) {
      const error = toApiError(err);
      if (read !== this.paneRead) return;
      if (error.code !== 'not_found') return this.show({ loading: false, error });
      this.show({ data: null, loading: false, error });
      for (const draft of Object.values(this.host.read().drafts)) if (draft.shortId === shortId) this.setDraft({ ...draft, gone: true });
    }
  }

  /** Re-read one task for its row and, if it is the one open, the pane. Throws what the daemon said. */
  async read(id: string): Promise<TaskDetail> {
    const client = this.client();
    const read = ++this.reads;
    this.rowRead.set(id, read);
    const open = this.open();
    const mine = open?.id === id;
    if (mine) this.paneRead = read;
    try {
      const task = await this.get(client, id, mine ? open.annotations : [], this.asked.task === id ? this.asked.size : 0);
      this.land(task, read);
      return task;
    } catch (err) {
      const error = toApiError(err);
      if (error.code === 'not_found') this.lost(id, read);
      // Any other failure keeps the copy on screen: the connection has its own word for it.
      else if (mine && read === this.paneRead) this.show({ loading: false });
      throw error;
    }
  }

  /** `read` where there is nobody to tell: after a write, after an event. */
  private reread(id: string): Promise<TaskDetail | null> {
    return this.read(id).catch(() => null);
  }

  /**
   * Re-read the open task after an event that may have changed or removed it.
   * One that only left the list still answers and stays open; one that no
   * longer exists is said to be gone (D307).
   */
  async refresh(): Promise<void> {
    const open = this.open();
    if (open !== null) await this.reread(open.id);
    else await this.load(this.host.read().route.sel);
  }

  /** One more page of annotations. */
  async loadOlder(): Promise<void> {
    const open = this.open();
    if (open === null || open.annotations_next_offset === null) return;
    const read = (this.paneRead = ++this.reads);
    this.asked = { task: open.id, size: open.annotations.length + ANNOTATIONS_PAGE };
    this.show({ loading: true, error: null });
    try {
      this.land(await this.get(this.client(), open.id, open.annotations, this.asked.size), read);
    } catch (err) {
      if (toApiError(err).code === 'not_found') this.lost(open.id, read);
      else if (read === this.paneRead) this.show({ loading: false, error: toApiError(err) });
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
    if ((this.rowRead.get(task.id) ?? 0) <= read) {
      this.rowRead.set(task.id, read);
      this.host.patchRow(task);
      const draft = this.host.read().drafts[task.id];
      if (draft?.gone === true) this.setDraft({ ...draft, gone: false });
    }
    if (read < this.paneRead) return;
    const { sel } = this.host.read().route;
    if (task.short_id === sel) {
      this.paneRead = read;
      this.show({ data: task, loading: false, error: null });
    } else if (this.open()?.id === task.id) {
      // It was given another number: the selected one names something else now, or nothing.
      void this.load(sel);
    }
  }

  /** The task is gone. Its number may be another task's by now, so the pane asks. */
  private lost(id: string, read: number): void {
    const draft = this.host.read().drafts[id];
    if (draft !== undefined) this.setDraft({ ...draft, gone: true });
    if (read === this.paneRead && this.open()?.id === id) void this.load(this.host.read().route.sel);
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
      const now = await this.read(guard.id);
      if (now._rev !== rev && !guard.same(now)) throw new ApiError('conflict', 'it changed since it was read');
    }
    for (;;) {
      try {
        const result = await client.request<T>(method, compared ? { ...params, expected_rev: rev } : params);
        await this.reread(id);
        return result;
      } catch (err) {
        // After a refusal too: `not_found` and `conflict` mean the pane is behind.
        const now = await this.reread(guard?.id ?? id);
        if (guard !== undefined && guard.id !== id) await this.reread(id);
        const again = compared && toApiError(err).code === 'conflict' && now !== null && now._rev > rev && guard.same(now);
        if (!again) throw err;
        rev = now._rev;
      }
    }
  }

  /**
   * Run `send` unless the last one for this task and field is still out, also
   * when the pane was closed and opened in between: the same intent is not
   * sent twice. Its refusal waits under the same key until it has been read.
   */
  async once(task: string, field: string, send: () => Promise<void>): Promise<boolean> {
    const key = paneKey(task, field);
    if (this.host.read().paneWrites[key]?.busy === true) return false;
    this.setWrite(key, { busy: true, error: null });
    try {
      await send();
      this.setWrite(key, null);
      return true;
    } catch (err) {
      this.setWrite(key, { busy: false, error: toApiError(err) });
      return false;
    }
  }

  /** Let a refusal go; a write that is out stays known. */
  settle(task: string, field: string): void {
    const key = paneKey(task, field);
    if (this.host.read().paneWrites[key]?.busy === false) this.setWrite(key, null);
  }

  /** Start, stop, done or reopen, from the pane, a row or the running card: one of them at a time. */
  press(id: string, method: string): Promise<boolean> {
    return this.once(id, 'actions', async () => void (await this.write(id, method, { ref: id })));
  }

  /** `task.add`; the caller selects the new task, events bring it onto the page. */
  create(fields: Record<string, unknown>): Promise<{ short_id: number }> {
    return this.client().request<{ short_id: number }>('task.add', fields);
  }

  private setWrite(key: string, value: PaneWrite | null): void {
    this.host.set({ paneWrites: withKey(this.host.read().paneWrites, key, value) });
  }

  // --- What was typed --------------------------------------------------------

  /** Keep, or with null drop, one pane field's text. */
  setText(task: string, kind: string, value: PaneText | null): void {
    this.host.set({ paneText: withKey(this.host.read().paneText, paneKey(task, kind), value) });
  }

  /** Drop a field's text once it was sent. Typed on meanwhile, it is the next one, and stays. */
  sent(task: string, kind: string, text: string): boolean {
    if ((this.host.read().paneText[paneKey(task, kind)]?.text ?? '') !== text) return false;
    this.setText(task, kind, null);
    return true;
  }

  /** Open an editor on `task`, as last read; an existing draft is kept. */
  edit(task: TaskDetail): void {
    if (this.host.read().drafts[task.id] === undefined) this.setDraft(newDraft(task));
  }

  setDraftValue(id: string, field: EditField, value: string): void {
    const draft = this.host.read().drafts[id];
    if (draft !== undefined) this.setDraft({ ...draft, values: { ...draft.values, [field]: value } });
  }

  discardDraft(id: string): void {
    this.host.set({ drafts: withKey(this.host.read().drafts, id, null) });
  }

  /** Reload: let the draft go and show the server's copy, or why it cannot be shown. */
  async reloadDraft(id: string): Promise<void> {
    const shortId = this.host.read().drafts[id]?.shortId;
    this.discardDraft(id);
    if (shortId === this.host.read().route.sel) await this.load(shortId);
  }

  /**
   * `task.modify` with the fields the user moved, against the draft's own base
   * unless the user chose to write over the revision the conflict showed them.
   * Only a success drops the draft and moves the task (re-read, never patched
   * from the draft); any refusal keeps every keystroke and records the
   * daemon's words.
   */
  async saveDraft(id: string, overRev?: number): Promise<void> {
    const draft = this.host.read().drafts[id];
    if (draft === undefined || draft.saving) return;
    const set = draftChanges(draft);
    if (Object.keys(set).length === 0) return this.discardDraft(id);
    this.setDraft({ ...draft, saving: true, error: null });
    try {
      await this.write(id, 'task.modify', { ref: id, set }, { id, rev: overRev ?? draft.baseRev, same: () => false });
    } catch (err) {
      const error = toApiError(err);
      const now = this.host.read().drafts[id];
      if (now !== undefined) this.setDraft({ ...now, saving: false, error, conflict: now.conflict || error.code === 'conflict' });
      return;
    }
    this.discardDraft(id);
  }

  private setDraft(draft: TaskDraft): void {
    this.host.set({ drafts: withKey(this.host.read().drafts, draft.id, draft) });
  }

  private client(): ApiClient {
    const client = this.host.client();
    if (client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return client;
  }
}

/** A copy of `record` with `key` set, or with null without it. */
function withKey<T>(record: Record<string, T>, key: string, value: T | null): Record<string, T> {
  const next = { ...record };
  if (value === null) delete next[key];
  else next[key] = value;
  return next;
}
