import { toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { draftChanges, newDraft, onTop, type EditField, type TaskDraft } from './edit';
import { keep as keepFor, keptFor, type Store } from './draftOwner';
import type { OpenTask } from './openTask';
import { FORM, nextEdit, paneKey, withKey, type PaneFields, type PaneHost } from './paneFields';

/** The edit forms in progress, in the store by the uuid of their task (D160, D329). */
export class EditDrafts {
  constructor(
    private readonly host: PaneHost,
    private readonly fields: PaneFields,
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
    this.fields.discard(id, FORM);
  }

  /** Let the draft go and show the server's copy, or why it cannot be shown. */
  async reload(id: string): Promise<void> {
    const shortId = this.get(id)?.shortId;
    this.discard(id);
    if (shortId !== undefined && shortId === this.host.read().route.sel) await this.task().loadByNumber(shortId);
  }

  /**
   * `task.modify` with the fields the user typed in, against the revision they
   * know unless they chose to write over the one the conflict showed them. A
   * refusal keeps every keystroke and the daemon's words.
   */
  async save(id: string, overRev?: number): Promise<void> {
    const [sent, to] = [this.get(id), this.fields.live()];
    if (sent === undefined) return;
    const set = draftChanges(sent);
    if (Object.keys(set).length === 0) return this.discard(id);
    await this.fields.submitOnce(id, FORM, async () => {
      try {
        const guard = { id, rev: overRev ?? sent.known, same: () => false };
        const { _rev } = await this.task().write<{ _rev: number }>(id, 'task.modify', { ref: id, set }, guard);
        this.landed(to, sent, _rev);
      } catch (err) {
        const now = this.get(id, to);
        const dropped = keptFor(this.host.read(), to).paneWrites[paneKey(id, FORM)]?.dropped === true;
        if (now !== undefined && !dropped && toApiError(err).code === 'conflict') this.put({ ...now, conflict: true }, to);
        throw err;
      }
    });
  }

  /** What was sent is saved. With nothing typed since, that ends the form; one opened since only learns the revision. */
  private landed(to: Store, sent: TaskDraft, rev: number): void {
    const now = this.get(sent.id, to);
    if (now === undefined) return;
    const typed = Object.entries(now.edits);
    const left = typed.filter(([field, edit]) => edit !== sent.edits[field as EditField]);
    if (typed.length > 0 && left.length === 0) return keepFor(this.host, to, { from: 'drafts', key: sent.id, value: null });
    this.put({ ...now, edits: Object.fromEntries(left), known: Math.max(now.known, rev), conflict: false }, to);
    const newest = this.task().newest(sent.id);
    if (newest !== undefined && to.owner === this.host.read().owner) this.read(newest);
  }

  /** The newest copy of the task. The one their own save made is what they edit now; any other is shown beside it. */
  read(task: TaskDetail): void {
    const draft = this.get(task.id);
    if (draft === undefined) return;
    const own = task._rev === draft.known && draft.baseRev !== draft.known;
    if (own || draft.gone) this.put({ ...(own ? onTop(draft, task) : draft), gone: false });
  }

  /** The task no longer exists: the form only shows what was typed. */
  gone(id: string): void {
    const draft = this.get(id);
    if (draft !== undefined && !draft.gone) this.put({ ...draft, gone: true });
  }

  /** Nothing answers to this number, so no task it was typed for has it any more. */
  numberGone(shortId: number): void {
    for (const draft of Object.values(this.host.read().drafts)) if (draft.shortId === shortId) this.gone(draft.id);
  }

  /** The draft of `id` kept for `to`, by default the store open now. */
  private get(id: string, to = this.fields.live()): TaskDraft | undefined {
    return keptFor(this.host.read(), to).drafts[id];
  }

  private put(draft: TaskDraft, to = this.fields.live()): void {
    keepFor(this.host, to, { from: 'drafts', key: draft.id, value: draft });
  }
}
