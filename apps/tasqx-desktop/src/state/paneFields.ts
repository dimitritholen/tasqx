import { maybeSaved, toApiError } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import type { GraphNodeType } from '../api/types';
import type { DashboardState } from './store';

/** What was typed in each field of the task pane, and the write each has out (D329). */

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
  /** What the thing it edits said when they read it. */
  base?: string;
  /** What a save of theirs put there since, until it has been read. */
  saved?: string;
  /** What it is about, in words, for when that is gone. */
  about?: string;
  /** What a reference typed here named when it was looked up. It stays that until the text changes. */
  target?: Match;
  /** Which edit left it so. */
  edit: number;
}

/** Whether what an edit is on says something its reader never saw and no save of theirs put there. */
export const movedOn = (typed: Pick<PaneText, 'base' | 'saved'>, now: string): boolean => now !== typed.base && now !== typed.saved;

let edits = 0;
/**
 * Names one edit; no two share a name, also not two that leave the same text.
 * A write takes the name of the edit it sends, and its answer is about that
 * edit only: what was typed since is the next one, whatever it says (D329).
 */
export const nextEdit = (): number => ++edits;

/** Something a task can be tied to or an annotation moved to, by its uuid. */
export interface Match {
  /** The node, `task:<uuid>`: what was picked, whatever its number becomes. */
  node: string;
  /** Only to show. */
  shortId: number | null;
  title: string;
  type: GraphNodeType;
}

/** A write that is out, or the refusal the last one got. */
export interface PaneWrite {
  busy: boolean;
  error: ApiError | null;
  /** The reader discarded what it sends: its refusal is not said over what they type next. */
  dropped?: boolean;
}

/** What the store keeps for the fields of the task pane, beside the edit drafts. */
export interface FieldsState {
  /** Unsent text, by `paneKey`. */
  paneText: Record<string, PaneText>;
  /** The writes that are out or were refused, by `paneKey`. */
  paneWrites: Record<string, PaneWrite>;
  /** The fields of a task, by its uuid, whose last write got no answer and may be saved. */
  unanswered: Record<string, string[]>;
}

export const NO_FIELDS: FieldsState = { paneText: {}, paneWrites: {}, unanswered: {} };

export const paneKey = (task: string, kind: string): string => `${task}:${kind}`;

/** What the parts of the store that belong to the pane read and change of it. */
export interface PaneHost {
  read: () => DashboardState;
  set: (patch: Partial<DashboardState>) => void;
}

/** A copy of `record` with `key` set, or with null without it. */
export function withKey<T>(record: Record<string, T>, key: string, value: T | null): Record<string, T> {
  const next = { ...record };
  if (value === null) delete next[key];
  else next[key] = value;
  return next;
}

export class PaneFields {
  constructor(private readonly host: PaneHost) {}

  /** Keep, or with null drop, one pane field's text. */
  setText(task: string, kind: string, value: Omit<PaneText, 'edit'> | null): void {
    this.keep(paneKey(task, kind), value === null ? null : { ...value, edit: nextEdit() });
  }

  /** The reader lets an edit go. A write it has out stays known: there is one at a time. */
  discard(task: string, kind: string): void {
    const key = paneKey(task, kind);
    const write = this.host.read().paneWrites[key];
    this.keep(key, null);
    if (write !== undefined) this.setWrite(key, { ...write, error: null, dropped: write.busy });
  }

  has(task: string, kind: string): boolean {
    return this.host.read().paneText[paneKey(task, kind)] !== undefined;
  }

  /** Something chosen beside the text changed what it means: that is an edit of it too. */
  touch(task: string, kind: string): void {
    const typed = this.host.read().paneText[paneKey(task, kind)];
    if (typed !== undefined) this.setText(task, kind, typed);
  }

  /** Remember what the reference in a field named, unless it was typed over since. */
  setTarget(task: string, kind: string, text: string, target: Match): void {
    const key = paneKey(task, kind);
    const typed = this.host.read().paneText[key];
    if (typed !== undefined && typed.text.trim() === text) this.keep(key, { ...typed, target });
  }

  /**
   * Run `send` unless the last one for this task and field is still out, also
   * when the pane was closed and opened in between: the same intent is not
   * sent twice. The text it sent goes once it has landed. Its refusal waits
   * under the same key until it has been read. For an edit `send` answers
   * what the newest read of the thing says.
   */
  async submitOnce(task: string, field: string, send: () => Promise<string | void>): Promise<boolean> {
    const key = paneKey(task, field);
    const { paneWrites, paneText } = this.host.read();
    if (paneWrites[key]?.busy === true) return false;
    const sent = paneText[key];
    this.setWrite(key, { busy: true, error: null });
    try {
      this.landed(key, sent, await send());
      this.setWrite(key, null);
      this.answered(task, field);
      return true;
    } catch (err) {
      const error = toApiError(err);
      const lost = maybeSaved(error);
      if (lost) this.unanswered(task, field);
      const dropped = this.host.read().paneWrites[key]?.dropped === true;
      this.setWrite(key, { busy: false, error: dropped || lost ? null : error });
      return false;
    }
  }

  /**
   * A write got no answer, so it may be saved. That is a fact of the task and
   * of no field: nothing that is opened, closed or discarded ends it.
   */
  private unanswered(task: string, field: string): void {
    const { [task]: fields = [] } = this.host.read().unanswered;
    if (!fields.includes(field)) this.setUnanswered(task, [...fields, field]);
  }

  /** The daemon has answered a later write of the same thing. */
  private answered(task: string, field: string): void {
    const fields = this.host.read().unanswered[task];
    if (fields?.includes(field) === true) this.setUnanswered(task, fields.filter((each) => each !== field));
  }

  /** The reader has looked what became of this task's unanswered writes. */
  checked(task: string): void {
    this.setUnanswered(task, []);
  }

  private setUnanswered(task: string, fields: string[]): void {
    this.host.set({ unanswered: withKey(this.host.read().unanswered, task, fields.length === 0 ? null : fields) });
  }

  /** The edit that was sent is done. One made since stays, on what was read and never on what was only sent. */
  private landed(key: string, sent: PaneText | undefined, read: string | void): void {
    const now = this.host.read().paneText[key];
    if (now === undefined || sent === undefined) return;
    if (now.edit === sent.edit) this.keep(key, null);
    else if (read === sent.text) this.keep(key, { ...now, base: read, saved: undefined });
    else this.keep(key, { ...now, saved: sent.text });
  }

  private keep(key: string, value: PaneText | null): void {
    this.host.set({ paneText: withKey(this.host.read().paneText, key, value) });
  }

  /** Let a refusal go; a write that is out stays known. */
  settle(task: string, field: string): void {
    const key = paneKey(task, field);
    const write = this.host.read().paneWrites[key];
    if (write?.busy === false) this.setWrite(key, { ...write, error: null });
  }

  /** With nothing out or refused there is nothing to keep. */
  private setWrite(key: string, value: PaneWrite | null): void {
    const kept = value !== null && (value.busy || value.error !== null);
    this.host.set({ paneWrites: withKey(this.host.read().paneWrites, key, kept ? value : null) });
  }
}
