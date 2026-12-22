import type { ApiError } from '../api/envelope';
import type { GraphNodeType } from '../api/types';

/** The shapes of what is typed in the task pane and of the write each field has out (D329). */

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
  /** The revision of the task its writer had read, where that is what the text is about. */
  rev?: number;
  /** What a reference typed here named when it was looked up. It stays that until the text changes. */
  target?: Match;
  /** Which edit left it so. */
  edit: number;
  /** The edit it was begun with: emptied, or given another meaning by a choice beside it, it is begun anew. */
  begun?: number;
}

/** Whether two texts of a field are the same as it stores them: an edit of a stored body keeps its whitespace, the rest is trimmed. */
export const sameText = (verbatim: boolean, one: string, other: string): boolean => (verbatim ? one === other : one.trim() === other.trim());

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
  /** What the field, or each field of the form, held when it was sent. */
  sent: Record<string, string>;
  /** The edit each of those was, by `nextEdit`: what was begun after it is not what was sent, whatever it says. */
  at?: Record<string, number>;
}

/** A copy of `record` with `key` set, or with null without it. */
export function withKey<T>(record: Record<string, T>, key: string, value: T | null): Record<string, T> {
  const next = { ...record };
  if (value === null) delete next[key];
  else next[key] = value;
  return next;
}
