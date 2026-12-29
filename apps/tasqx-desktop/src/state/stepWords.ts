import type { EventRow, TaskDetail } from '../api/types';
import { activityLine } from './activity';

/** Steps in words (D395): the sentences of the activity list, with titles. Nobody in the app knows a step by its number. */

export type Named = Pick<TaskDetail, 'id' | 'short_id' | 'title'>;
type Payload = EventRow['payload'];

export interface Undone {
  changes: { short_id: number; title: string; reverted: { op: string }; restored: { fields?: Payload } | null }[];
}
export interface Redone {
  step: number;
  op: string;
  tasks: Named[];
  events: EventRow[];
}

/** An undo, of one step or of the newest, or a redo. */
export interface Press {
  step?: number;
  does: 'undone' | 'redone';
}

/** One row of `event.steps`, and what it answers with it. */
export interface StepRow {
  step: number;
  state: 'undoable' | 'refused' | 'undone' | 'undo' | 'redoable';
  why: string | null;
  tasks: Named[];
  events: EventRow[];
}
export interface StepList {
  next: number | null;
  steps: StepRow[];
}

/** A change in the words of the activity list, with the title. */
export function sentence(op: string, payload: Payload, { short_id: shortId, title }: Omit<Named, 'id'>): string {
  const { before, after } = activityLine({ entity: 'task', entity_id: '', op, payload }, { tasks: new Map([['', shortId]]), projects: new Map() });
  return `${before}#${shortId} “${title}”${after}`;
}

function andMore(tasks: number[]): string {
  const more = new Set(tasks).size - 1;
  return more < 1 ? '' : `, and ${more} more ${more === 1 ? 'task' : 'tasks'}`;
}

/** The change that was written last speaks for the step, as in the daemon's own answer. */
export function undoneText({ changes }: Undone): string {
  const { reverted, restored, ...task } = changes[0]!;
  return `Undone: ${sentence(reverted.op, restored?.fields ?? null, task)}${andMore(changes.map((each) => each.short_id))}`;
}

export function redoneText({ op, tasks, events }: Redone): string {
  const last = events.filter((event) => event.op === op).at(-1);
  const task = tasks.find(({ id }) => id === last?.entity_id) ?? tasks[0]!;
  return `Redone: ${sentence(op, last?.payload ?? null, task)}${andMore(tasks.map((each) => each.short_id))}`;
}

/** What `step` did to one of the tasks, by what it wrote last there; an undo is named by what it took back. */
function didTo({ events, tasks }: StepRow, among: Named[]): string | null {
  const task = tasks.find(({ id }) => among.some((each) => each.id === id)) ?? tasks[0];
  const last = events.filter((event) => event.entity_id === task?.id).at(-1);
  if (task === undefined || last === undefined) return null;
  const reverted = last.payload?.['reverted_op'];
  return sentence(typeof reverted === 'string' ? reverted : last.op, null, task);
}

/**
 * Why a press was refused. The core gives the later step that is in the way as
 * data, and any other reason only as a sentence for a terminal.
 */
export function refusedText({ next, steps }: StepList, later: unknown, press: Press): string {
  const ours = steps.find((row) => (press.does === 'redone' ? row.state === 'undo' && row.why !== null : row.step === (press.step ?? next)));
  const inTheWay = steps.find(({ step }) => step === later);
  const then = inTheWay && didTo(inTheWay, ours?.tasks ?? []);
  if (then) return `${then} later, so this cannot be ${press.does}. Nothing was changed.`;
  const what = ours && didTo(ours, []);
  return `This cannot be ${press.does}${what ? `: ${what}` : ''}. Nothing was changed.`;
}
