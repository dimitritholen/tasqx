import type { ApiError } from '../api/envelope';
import type { EventRow, TaskDetail } from '../api/types';
import { isMac } from '../platform';
import { activityLine, EDITS, fieldNames, severalLine } from './activity';
import { changedNames } from './bulkChange';
import type { BulkChange } from './bulkChange';
import { EDIT_FIELDS } from './edit';

/** Steps in words (D395): the sentences of the activity list, with titles. Nobody in the app knows a step by its number. */

export type Named = Pick<TaskDetail, 'id' | 'short_id' | 'title'>;
type Payload = EventRow['payload'];
/** A task in a sentence: its title may not be known here. */
type About = { short_id: number; title?: string };

export interface Undone {
  changes: { short_id: number; title: string; reverted: { op: string }; restored: { fields?: Payload; removed?: string[]; task?: number; removed_spawn?: number } | null }[];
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
  if (method === 'task.bulk') {
    const changes = params['changes'] as [BulkChange, ...BulkChange[]];
    const { count } = result as { count: number };
    const op = SAID.get(changes[0].method)!;
    return op === 'done' || op === 'cancel' ? severalLine(op, count) : `${severalLine('modify', count)}: ${changedNames(changes).join(', ')}`;
  }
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

/** What a step did, or took back, to one task. */
interface Did {
  op: string;
  payload: Payload;
  task: About;
}

/** Whether it says that the task had all of the tags already. */
const addedNothing = ({ op, payload }: Did): boolean => op === 'tag.add' && Array.isArray(payload?.['added']) && payload['added'].length === 0;

/** The kinds of change in the order of the forms, tags first. The daemon has them by letter. */
function editNames(did: Did[]): string[] {
  const names = new Set(did.flatMap((each) => (each.op === 'modify' ? fieldNames(each.payload) : addedNothing(each) ? [] : ['tags'])));
  if (did.every(addedNothing)) names.add('tags');
  const known = ['tags', ...EDIT_FIELDS].filter((name) => names.delete(name));
  return [...known, ...names];
}

/** `did` in the words of the message of the change itself, newest first; null where one change has to speak for the rest. */
function wholeStep(did: Did[]): string | null {
  const [newest] = did as [Did, ...Did[]];
  const count = new Set(did.map(({ task }) => task.short_id)).size;
  if ((did.length > 1 || newest.op === 'modify') && did.every(({ op }) => EDITS.has(op))) {
    const names = editNames(did);
    return count > 1 ? `${severalLine('modify', count)}: ${names.join(', ')}` : sentence('modify', Object.fromEntries(names.map((name) => [name, true])), newest.task);
  }
  return count > 1 && did.every(({ op }) => op === newest.op) ? severalLine(newest.op, count) : null;
}

/** The change that was written last speaks for a step of more than one kind, as in the daemon's own answer. */
function stepText(did: Did[], reached: number[]): string {
  const { op, payload, task } = did[0]!;
  return wholeStep(did) ?? sentence(op, payload, task) + andMore(reached);
}

export function undoneText({ changes }: Undone): string {
  const did = changes.map(({ reverted, restored, ...task }) => ({ op: reverted.op, payload: restored?.fields ?? { added: restored?.removed }, task }));
  // The task a note went back to, and the next occurrence that is gone again.
  const reached = changes.flatMap((each) => [each.short_id, each.restored?.task, each.restored?.removed_spawn]);
  return `Undone: ${stepText(did, reached.filter((id) => id !== undefined))}`;
}

export function redoneText({ op, tasks, events }: Redone): string {
  const named = new Map(tasks.map((task) => [task.id, task]));
  const did = events.flatMap(({ op: wrote, payload, entity_id: id }) => {
    const task = named.get(id);
    // The next occurrence is part of the completion that made it.
    return task === undefined || payload?.['spawned_from'] !== undefined ? [] : [{ op: wrote, payload, task }];
  });
  // An add that is done again is written as a reopen.
  const isSaid = did.some((each) => each.op === op);
  return `Redone: ${stepText(isSaid ? did.reverse() : [{ op, payload: null, task: tasks[0]! }], tasks.map((each) => each.short_id))}`;
}

/**
 * Why a press was refused. The words of the core name steps and commands of a
 * terminal, so this says only what is true of every such refusal. The one over
 * a later change has data, and the task in its sentence.
 */
export function refusedText({ data, message }: ApiError, { step, does }: Press): string {
  if (data?.['data'] !== undefined) {
    const task = / on (#\d+) \(`/.exec(message)?.[1] ?? 'The task';
    return `${task} was changed again after that, so this cannot be ${does}. Nothing was changed.`;
  }
  // The key never goes on to an older step by itself (D391).
  if (does === 'undone' && step === undefined) return `Your last change cannot be undone, and ${isMac() ? '⌘Z' : 'Ctrl+Z'} does not skip it. Nothing was changed.`;
  return `This cannot be ${does}. Nothing was changed.`;
}
