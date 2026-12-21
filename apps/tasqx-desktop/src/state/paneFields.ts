import { toApiError } from '../api/envelope';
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
  /** What the thing it edits said when they began. */
  base?: string;
  /** What it is about, in words, for when that is gone. */
  about?: string;
  /** What a reference typed here named when it was looked up. It stays that until the text changes. */
  target?: Match;
  /** Which edit left it so. */
  edit: number;
}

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
}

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

  /** Keep, or with null drop, one pane field's text. Back at what it edits, it is an edit only of a write that is out. */
  setText(task: string, kind: string, value: Omit<PaneText, 'edit'> | null): void {
    const key = paneKey(task, kind);
    const same = value === null || (value.text === value.base && this.host.read().paneWrites[key]?.busy !== true);
    this.keep(key, same ? null : { ...value, edit: nextEdit() });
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
   * under the same key until it has been read.
   */
  async submitOnce(task: string, field: string, send: () => Promise<void>): Promise<boolean> {
    const key = paneKey(task, field);
    const { paneWrites, paneText } = this.host.read();
    if (paneWrites[key]?.busy === true) return false;
    const sent = paneText[key];
    this.setWrite(key, { busy: true, error: null });
    try {
      await send();
      this.landed(key, sent);
      this.setWrite(key, null);
      return true;
    } catch (err) {
      this.setWrite(key, { busy: false, error: toApiError(err) });
      this.rest(key);
      return false;
    }
  }

  /** `sent` is what the daemon has now: it goes, and what was typed since stands on it. */
  private landed(key: string, sent: PaneText | undefined): void {
    const now = this.host.read().paneText[key];
    if (now === undefined || sent === undefined) return;
    if (now.edit === sent.edit) return this.keep(key, null);
    if (now.base !== undefined) this.keep(key, { ...now, base: sent.text, about: sent.text });
    this.rest(key);
  }

  /** With no write out, a text that says what it edits is no edit. */
  private rest(key: string): void {
    const now = this.host.read().paneText[key];
    if (now !== undefined && now.text === now.base) this.keep(key, null);
  }

  private keep(key: string, value: PaneText | null): void {
    this.host.set({ paneText: withKey(this.host.read().paneText, key, value) });
  }

  /** Let a refusal go; a write that is out stays known. */
  settle(task: string, field: string): void {
    const key = paneKey(task, field);
    if (this.host.read().paneWrites[key]?.busy === false) this.setWrite(key, null);
  }

  private setWrite(key: string, value: PaneWrite | null): void {
    this.host.set({ paneWrites: withKey(this.host.read().paneWrites, key, value) });
  }
}
