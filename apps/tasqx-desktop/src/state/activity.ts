import type { EventRow } from '../api/types';
import type { IconName } from '../ui/icons';

/**
 * The event log as sentences (task 104, D328). An event names its task by
 * uuid only, and the first characters of a UUIDv7 are its timestamp, so a task
 * is named by its short id or not at all.
 */

export type TaskName = number | null | 'unread';

export interface Names {
  /** Task uuid to short id; null when the daemon no longer has the task, `unread` when it did not say. */
  tasks: ReadonlyMap<string, TaskName>;
  projects: ReadonlyMap<string, string>;
}

/** What each op did, and to what: `%` is the subject. An op not here is spelled out. */
const SENTENCES: Record<string, Record<string, [sentence: string, icon: IconName]>> = {
  task: {
    add: ['Added %', 'plus'],
    accept: ['Accepted %', 'check'],
    adjust_tracked: ['Adjusted the time on %', 'edit'],
    'annotation.add': ['Annotated %', 'notes'],
    'annotation.move': ['Moved a note to %', 'notes'],
    'annotation.remove': ['Removed a note from %', 'notes'],
    'annotation.update': ['Edited a note on %', 'notes'],
    briefed: ['Briefed an agent on %', 'memory'],
    cancel: ['Cancelled %', 'close'],
    'check.add': ['Added a check to %', 'tasks'],
    'check.remove': ['Removed a check from %', 'tasks'],
    'check.set': ['Set a check on %', 'tasks'],
    claim: ['Claimed %', 'tasks'],
    'dependency.add': ['Added a blocker to %', 'graph'],
    'dependency.remove': ['Removed a blocker from %', 'graph'],
    done: ['Done %', 'check'],
    duplicate: ['Marked % a duplicate', 'close'],
    'git.ref': ['Linked git to %', 'graph'],
    import: ['Imported %', 'plus'],
    modify: ['Changed %', 'edit'],
    release: ['Released %', 'tasks'],
    reminded: ['Reminded about %', 'alert'],
    renew: ['Renewed the claim on %', 'tasks'],
    reopen: ['Reopened %', 'refresh'],
    start: ['Started %', 'play'],
    stop: ['Stopped %', 'stop'],
    'tag.add': ['Tagged %', 'edit'],
    'tag.normalize': ['Tidied the tags of %', 'edit'],
    'tag.remove': ['Untagged %', 'edit'],
    takeover: ['Took over %', 'tasks'],
    'token.add': ['Counted tokens on %', 'reports'],
    'token.correct': ['Corrected a token count on %', 'reports'],
    'token.remove': ['Removed a token count from %', 'reports'],
    'tokens.attributed': ['Attributed tokens to %', 'reports'],
    undo: ['Undid a change to %', 'refresh'],
  },
  project: {
    archive: ['Archived %', 'projects'],
    create: ['Created %', 'projects'],
    import: ['Imported %', 'projects'],
    unarchive: ['Unarchived %', 'projects'],
    use: ['Made % the default', 'projects'],
  },
  note: {
    import: ['Imported %', 'notes'],
    'note.add': ['Captured %', 'notes'],
    'note.promote': ['Promoted %', 'notes'],
    'note.remove': ['Removed %', 'notes'],
    'note.update': ['Edited %', 'notes'],
  },
  doc: {
    'memory.add': ['Remembered %', 'memory'],
    'memory.remove': ['Forgot %', 'memory'],
    'memory.update': ['Updated %', 'memory'],
  },
  link: {
    'link.add': ['Linked two items', 'graph'],
    'link.remove': ['Removed a link', 'graph'],
  },
};

const word = (payload: EventRow['payload'], key: string): string | undefined => {
  const value = payload?.[key];
  return typeof value === 'string' ? value : undefined;
};

/** What a line says of an event. */
type Said = Pick<EventRow, 'entity' | 'entity_id' | 'op' | 'payload'>;

/** The short id of an event's task; undefined while it is still being read. That it is gone counts for more than the number its event has. */
function shortId(event: Said, names: Names): TaskName | undefined {
  const known = names.tasks.get(event.entity_id);
  if (known === null || typeof known === 'number') return known;
  const own = event.payload?.['short_id'];
  return typeof own === 'number' ? own : known;
}

function subject(event: Said, names: Names): string {
  const { entity, payload } = event;
  if (entity === 'project') {
    const name = word(payload, 'name') ?? names.projects.get(event.entity_id);
    return name === undefined ? 'a project' : `project ${name}`;
  }
  if (entity === 'doc') return word(payload, 'title') ?? 'a memory doc';
  const id = shortId(event, names);
  if (entity === 'note') return typeof id === 'number' ? `note #${id}` : 'a note';
  if (entity !== 'task') return `a ${entity}`;
  if (id === null) return 'a removed task';
  if (id === 'unread') return 'a task (its number could not be read)';
  return id === undefined ? 'a task' : `#${id}`;
}

/** Which fields a modify wrote. */
export const fieldNames = (payload: EventRow['payload']): string[] => Object.keys(payload ?? {}).filter((key) => key !== 'before' && key !== 'after');

/** `Changed #3: due, title`. */
function fields(event: Said): string {
  if (event.entity !== 'task' || event.op !== 'modify') return '';
  const names = fieldNames(event.payload);
  return names.length === 0 ? '' : `: ${names.join(', ')}`;
}

export interface ActivityLine {
  text: string;
  icon: IconName;
  /** The sentence around its subject. */
  before: string;
  after: string;
  /** The task it is about, to open it by; null for anything else, and for a task that is gone or has no name. */
  task: { id: string; shortId: number } | null;
}

/** `others` stands behind its subject: ` and 4 more tasks`. */
export function activityLine(event: Said, names: Names, others = ''): ActivityLine {
  const [sentence, icon] = SENTENCES[event.entity]?.[event.op] ?? [`${event.op} %`, 'edit'];
  const [before = '', rest] = sentence.split('%');
  const after = others + (rest ?? '') + fields(event);
  const id = event.entity === 'task' ? shortId(event, names) : null;
  return {
    text: rest === undefined ? before : before + subject(event, names) + after,
    icon,
    before,
    after,
    task: typeof id === 'number' ? { id: event.entity_id, shortId: id } : null,
  };
}

/** `Done 3 tasks`: one step on several, none of them named. */
export function severalLine(op: string, count: number): string {
  return SENTENCES['task']![op]![0].replace('%', `${count} tasks`);
}

/**
 * The tasks these events are about that the daemon has to be asked for, each
 * once: those nothing names yet, and those that may be gone. Only undoing the
 * completion of a repeating task removes one, the next in line, whose own
 * event keeps its number; that undo is newer, so it is in the same tail.
 */
export function tasksToAsk(events: EventRow[], tasks: Names['tasks'], doubted: ReadonlySet<string> = new Set()): string[] {
  const undone = events.some(({ op }) => op === 'undo');
  const names = { tasks, projects: new Map<string, string>() };
  const ask = events.filter((event) => event.entity === 'task' && (undone || doubted.has(event.entity_id) || shortId(event, names) === undefined));
  return [...new Set(ask.map((event) => event.entity_id))];
}

/** One line of the panel: an event, several imports in a row, or what one step did to several tasks, an event of each. `more`: it may go on before the oldest event read. */
export type ActivityItem = { events: EventRow[]; more: boolean };

/** What the reader does as one change of a task, in as many events as there are kinds. */
export const EDITS: ReadonlySet<string> = new Set(['modify', 'tag.add', 'tag.remove']);

const edited = ({ op, payload }: EventRow): EventRow['payload'] => (op === 'modify' ? payload : { tags: true });

/** Whether `event` goes with `item`, whose events came right after it. */
function isSameItem(item: EventRow[], event: EventRow): boolean {
  const [first] = item as [EventRow, ...EventRow[]];
  const isEdit = EDITS.has(event.op) && EDITS.has(first.op);
  if ((first.op !== event.op && !isEdit) || first.entity !== event.entity) return false;
  if (event.op === 'import') return true;
  if (event.entity !== 'task' || typeof event.step !== 'number' || event.step !== first.step) return false;
  return event.op === 'undo' || isEdit || !item.some((each) => each.entity_id === event.entity_id);
}

/**
 * The tail as things the user did: a run of imports is one item (D328), and
 * what an `undo` wrote beside itself, marked `undoes`, is that undo (D389, D392).
 * One step is one item for all the tasks it did the same to, also when it is
 * undone (D396, D397). The next occurrence is part of the completion that made it.
 */
export function activityItems(events: EventRow[], limit: number): ActivityItem[] {
  const items: ActivityItem[] = [];
  for (const event of events) {
    const from = word(event.payload, 'spawned_from');
    if (word(event.payload, 'undoes') !== undefined || events.some(({ op, entity_id: id }) => op === 'done' && id === from)) continue;
    const last = items.at(-1)?.events;
    if (last === undefined || !isSameItem(last, event)) {
      items.push({ events: [event], more: false });
      continue;
    }
    const at = event.op === 'import' ? -1 : last.findIndex((each) => each.entity_id === event.entity_id);
    if (at < 0) last.push(event);
    // An undo has an event for each change it took back, and is said once.
    else if (event.op !== 'undo') last[at] = { ...last[at]!, op: 'modify', payload: { ...edited(event), ...edited(last[at]!) } };
  }
  const oldest = items.at(-1);
  if (oldest !== undefined && oldest.events.length > 1 && events.length >= limit) oldest.more = true;
  return items;
}
