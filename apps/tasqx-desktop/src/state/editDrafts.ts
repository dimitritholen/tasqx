import { toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { draftChanges, newDraft, type EditField, type TaskDraft } from './edit';
import type { OpenTask } from './openTask';
import { withKey, type PaneHost } from './paneFields';

/** The edit forms in progress, in the store by the uuid of their task (D160, D329). */
export class EditDrafts {
  constructor(
    private readonly host: PaneHost,
    private readonly task: () => OpenTask,
  ) {}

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
    if (shortId === this.host.read().route.sel) await this.task().load(shortId);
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
      await this.task().write(id, 'task.modify', { ref: id, set }, { id, rev: overRev ?? draft.baseRev, same: () => false });
    } catch (err) {
      const error = toApiError(err);
      const now = this.host.read().drafts[id];
      if (now !== undefined) this.setDraft({ ...now, saving: false, error, conflict: now.conflict || error.code === 'conflict' });
      return;
    }
    this.discardDraft(id);
  }

  setDraft(draft: TaskDraft): void {
    this.host.set({ drafts: withKey(this.host.read().drafts, draft.id, draft) });
  }
}
