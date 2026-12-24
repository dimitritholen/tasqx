import type { TaskDetail } from '../api/types';
import { typedDate } from './due';

/**
 * A task edit in progress (D160): the values as the user is typing them, the
 * values and `_rev` they were read at, and what the last save attempt said.
 * Drafts live in the store, keyed by uuid, so a resync, a reconnect or a
 * trip to another screen cannot drop one; only Save, Reload or Discard does.
 */

/** The `task.modify` fields the editor offers, in form order. */
export const EDIT_FIELDS = ['title', 'project', 'priority', 'due', 'scheduled', 'wait', 'estimate'] as const;

export type EditField = (typeof EDIT_FIELDS)[number];

/** Every field as text; `''` is "none". */
export type EditValues = Record<EditField, string>;

export const EDIT_LABELS: Record<EditField, string> = {
  title: 'Title',
  project: 'Project',
  priority: 'Priority',
  due: 'Due',
  scheduled: 'Scheduled',
  wait: 'Wait',
  estimate: 'Estimate',
};

export interface TaskDraft {
  id: string;
  /** What to call the task; it is not what a save writes to. */
  shortId: number;
  /** The revision `base` was read at. */
  baseRev: number;
  /** That one, or a later one a save of theirs made: what the next save sends as `expected_rev`. */
  known: number;
  base: EditValues;
  values: EditValues;
  /** The last edit of each field that is still to be saved, by `nextEdit`. */
  edits: Partial<Record<EditField, number>>;
  /** The server refused `baseRev`: someone else wrote first. */
  conflict: boolean;
  /** The task no longer exists; the draft is kept so nothing typed is lost. */
  gone: boolean;
}

const DATES: ReadonlySet<EditField> = new Set<EditField>(['due', 'scheduled', 'wait']);

export function editValues(task: TaskDetail): EditValues {
  const values = {} as EditValues;
  for (const field of EDIT_FIELDS) {
    const stored = task[field] ?? '';
    values[field] = DATES.has(field) ? typedDate(stored) : stored;
  }
  return values;
}

export function newDraft(task: TaskDetail): TaskDraft {
  const base = editValues(task);
  return { id: task.id, shortId: task.short_id, baseRev: task._rev, known: task._rev, base, values: base, edits: {}, conflict: false, gone: false };
}

/**
 * The `set` a save sends: the fields the user typed in, `''` as a clear. Also
 * one that reads as it did: what it would be compared with may be out of date.
 */
export function draftChanges(draft: TaskDraft): Record<string, string | null> {
  const set: Record<string, string | null> = {};
  for (const field of EDIT_FIELDS) {
    if (draft.edits[field] !== undefined) set[field] = draft.values[field].trim() || null;
  }
  return set;
}

/** What is still to be saved, a field a line. */
export function changesText(draft: TaskDraft): string {
  return Object.entries(draftChanges(draft))
    .map(([field, value]) => `${EDIT_LABELS[field as EditField]}: ${value ?? '(none)'}`)
    .join('\n');
}

/** The draft on a copy of the task that holds no more than its own saves: what is still to be saved, on that. */
export function onTop(draft: TaskDraft, task: TaskDetail): TaskDraft {
  const base = editValues(task);
  const values = { ...base };
  for (const field of EDIT_FIELDS) if (draft.edits[field] !== undefined) values[field] = draft.values[field];
  return { ...draft, baseRev: task._rev, base, values };
}

/** The server already holds a newer revision than the draft was read at. */
export function isStale(draft: TaskDraft, server: TaskDetail | null): boolean {
  return server !== null && server.id === draft.id && server._rev > draft.baseRev;
}

export interface CompareRow {
  field: EditField;
  label: string;
  yours: string;
  /** Null when the server's value is unknown (the task is gone). */
  server: string | null;
  /** Changed on both sides since the draft was read: saving would overwrite theirs. */
  clash: boolean;
}

/** Every field the user or the server moved since the draft's base. */
export function compareRows(draft: TaskDraft, server: TaskDetail | null): CompareRow[] {
  const theirs = server === null ? null : editValues(server);
  const rows: CompareRow[] = [];
  for (const field of EDIT_FIELDS) {
    const yours = draft.values[field].trim();
    const mine = draft.edits[field] !== undefined;
    const there = theirs !== null && theirs[field] !== draft.base[field];
    if (!mine && !there) continue;
    rows.push({ field, label: EDIT_LABELS[field], yours, server: theirs?.[field] ?? null, clash: mine && there && yours !== theirs?.[field] });
  }
  return rows;
}
