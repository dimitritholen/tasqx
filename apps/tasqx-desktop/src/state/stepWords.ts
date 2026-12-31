import type { EventRow, TaskDetail } from '../api/types';
import { isMac } from '../platform';
import { activityLine } from './activity';

/** Steps in words (D395): the sentences of the activity list, with titles. Nobody in the app knows a step by its number. */

export type Named = Pick<TaskDetail, 'id' | 'short_id' | 'title'>;
type Payload = EventRow['payload'];
/** A task in a sentence: its title may not be known here. */
type About = { short_id: number; title?: string };

export interface Undone {
  changes: { short_id: number; title: string; reverted: { op: string }; restored: { fields?: Payload; task?: number; removed_spawn?: number } | null }[];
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
function sentence(op: string, payload: Payload, { short_id: shortId, title }: About): string {
  const { before, after } = activityLine({ entity: 'task', entity_id: '', op, payload }, { tasks: new Map([['', shortId]]), projects: new Map() });
  return `${before}#${shortId}${title === undefined ? '' : ` “${title}”`}${after}`;
}

/** The writes that have a line, by what the log calls them. The pane asks before those that `undo` never takes back, or says them itself. */
const SAID = new Map([
  ...['add', 'done', 'cancel', 'reopen', 'start', 'stop', 'modify'].map((op) => [`task.${op}`, op] as const),
  ...['tag.add', 'tag.remove', 'annotation.add', 'annotation.update', 'annotation.move', 'dependency.remove'].map((op) => [op, op] as const),
]);
const DECIDED = new Map<unknown, string>([['accept', 'accept'], ['decline', 'cancel']]);

/** What a write did, from what was sent and answered; null for one that has no line. `title` is what the task was called before it. */
export function wroteText(method: string, params: Record<string, unknown>, result: unknown, title?: string): string | null {
  const op = method === 'task.triage' ? DECIDED.get(params['action']) : SAID.get(method);
  if (op === undefined) return null;
  const answer = result as { short_id: number; title?: string; to?: About };
  // A note is said to be where it is now, as the log has it.
  if (answer.to !== undefined) return sentence(op, null, answer.to);
  const set = method === 'task.modify' ? (params['set'] as Record<string, unknown>) : null;
  const newTitle = set?.['title'] as string | undefined;
  return sentence(op, set, { short_id: answer.short_id, title: newTitle ?? answer.title ?? title });
}

function andMore(tasks: number[]): string {
  const more = new Set(tasks).size - 1;
  return more < 1 ? '' : `, and ${more} more ${more === 1 ? 'task' : 'tasks'}`;
}

/** The change that was written last speaks for the step, as in the daemon's own answer. */
export function undoneText({ changes }: Undone): string {
  const { reverted, restored, ...task } = changes[0]!;
  // The task a note went back to, and the next occurrence that is gone again.
  const reached = changes.flatMap((each) => [each.short_id, each.restored?.task, each.restored?.removed_spawn]);
  const tasks = reached.filter((id) => id !== undefined);
  return `Undone: ${sentence(reverted.op, restored?.fields ?? null, task)}${andMore(tasks)}`;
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
  // The key never goes on to an older step by itself (D391).
  const stuck = press.does === 'undone' && press.step === undefined ? ` ${isMac() ? '⌘Z' : 'Ctrl+Z'} cannot go further back than this.` : '';
  const then = inTheWay && didTo(inTheWay, ours?.tasks ?? []);
  if (then) return `${then} later, so this cannot be ${press.does}. Nothing was changed.${stuck}`;
  const what = ours && didTo(ours, []);
  return `This cannot be ${press.does}${what ? `: ${what}` : ''}. Nothing was changed.${stuck}`;
}
