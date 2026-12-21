import { toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { draftChanges, editValues, newDraft, rebase, type EditField, type Saved, type TaskDraft } from './edit';
import type { OpenTask } from './openTask';
import { nextEdit, withKey, type PaneHost } from './paneFields';

/** The edit forms in progress, in the store by the uuid of their task (D160, D329). */
export class EditDrafts {
  constructor(
    private readonly host: PaneHost,
    private readonly task: () => OpenTask,
  ) {}

  /** Open an editor on `task`, as last read; an existing draft is kept. */
  open(task: TaskDetail): void {
    if (this.get(task.id) === undefined) this.put(newDraft(task));
  }

  setValue(id: string, field: EditField, value: string): void {
    const draft = this.get(id);
    if (draft === undefined) return;
    this.put({ ...draft, values: { ...draft.values, [field]: value }, edits: { ...draft.edits, [field]: nextEdit() } });
  }

  discard(id: string): void {
    this.host.set({ drafts: withKey(this.host.read().drafts, id, null) });
  }

  /** Let the draft go and show the server's copy, or why it cannot be shown. */
  async reload(id: string): Promise<void> {
    const shortId = this.get(id)?.shortId;
    this.discard(id);
    if (shortId !== undefined && shortId === this.host.read().route.sel) await this.task().loadByNumber(shortId);
  }

  /**
   * `task.modify` with the fields the user moved, against the draft's own base
   * unless the user chose to write over the revision the conflict showed them.
   * A refusal keeps every keystroke and records the daemon's words. A success
   * drops the draft, or keeps what was typed since on top of what was saved.
   */
  async save(id: string, overRev?: number): Promise<void> {
    const sent = this.get(id);
    if (sent === undefined || sent.saving) return;
    const set = draftChanges(sent);
    if (Object.keys(set).length === 0) return this.discard(id);
    // Written over what the conflict showed: that is what the other fields are now.
    const { data } = this.host.read().selected;
    const base = data?.id === id && data._rev === overRev ? editValues(data) : sent.base;
    this.put({ ...sent, saving: true, error: null });
    try {
      const guard = { id, rev: overRev ?? sent.baseRev, same: () => false };
      const saved = await this.task().write<Saved>(id, 'task.modify', { ref: id, set }, guard);
      const now = this.get(id);
      const next = now === undefined ? null : rebase(now, { ...sent, base }, saved);
      if (next === null) this.discard(id);
      else this.put(next);
    } catch (err) {
      const error = toApiError(err);
      const now = this.get(id);
      if (now !== undefined) this.put({ ...now, saving: false, error, conflict: now.conflict || error.code === 'conflict' });
    }
  }

  /** Whether the task still exists: without it the form only shows what was typed. */
  setGone(id: string, gone: boolean): void {
    const draft = this.get(id);
    if (draft !== undefined && draft.gone !== gone) this.put({ ...draft, gone });
  }

  /** Nothing answers to this number, so no task it was typed for has it any more. */
  numberGone(shortId: number): void {
    for (const draft of Object.values(this.host.read().drafts)) if (draft.shortId === shortId) this.setGone(draft.id, true);
  }

  private get(id: string): TaskDraft | undefined {
    return this.host.read().drafts[id];
  }

  private put(draft: TaskDraft): void {
    this.host.set({ drafts: withKey(this.host.read().drafts, draft.id, draft) });
  }
}
