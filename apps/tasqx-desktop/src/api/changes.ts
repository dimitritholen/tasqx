import type { TaskChangedData } from './envelope';

/**
 * What each event the daemon publishes makes out of date (DESIGN.md D307).
 * This table is the only place that decides it: the connection resyncs on an
 * op that is not in it, and `state/events.ts` re-reads what it names. An
 * event says which task changed, not what else moved with it, so an op is
 * listed by everything its write can reach in the engine.
 *
 * - `page`: the rows on screen, their order, which tasks belong there and the total
 * - `counts`: the status counts, the card totals and the running card
 * - `detail`: the open task, when it is the one the event names
 * - `open`: the open task whichever the event names, because the write can
 *   unblock, re-point or delete another task without an event of its own
 * - `projects`, `notes`: those lists
 * - `charts`: what the dashboard's panels and the Charts screen draw (D328): a
 *   task's status, dates, project, blockers, tags, estimate or tracked time
 * - `activity`: the dashboard's tail of the event log, so every logged op
 * - `reports`: the Reports table and the counts on Projects: a task's project,
 *   status, priority, deadline, estimate or tracked time
 * - `memory`: the Memory list and the document open beside it: a document, a
 *   note on a task and that task's title and project, or a link
 * - `graph`: the neighbourhood on the Graph screen: a node, when it was last
 *   modified, or an edge
 * - `triage`: the inbox: which tasks are proposals, their titles, and the task
 *   each was found on, which is a link
 * - `sync`: how sync stands (D379), which no task says: `sync.changed` does
 */
export type Stale = 'page' | 'counts' | 'detail' | 'open' | 'projects' | 'notes' | 'charts' | 'activity' | 'reports' | 'memory' | 'graph' | 'triage' | 'sync';

/** What is counted on a task itself: its `modified` stays. */
const COUNTED: readonly Stale[] = ['page', 'detail', 'activity'];
/** One task's own fields: it may enter, leave or move on the page. */
const FIELDS: readonly Stale[] = [...COUNTED, 'graph'];
/** A note on a task: Memory finds those. */
const ANNOTATED: readonly Stale[] = [...FIELDS, 'memory'];
/** Fields a chart draws as well. */
const CHARTED: readonly Stale[] = [...FIELDS, 'charts'];
/** The timer: this task's fields, and what is running. */
const TIMER: readonly Stale[] = [...CHARTED, 'counts', 'reports'];
/** A blocker: other tasks move with it. */
const BLOCKER: readonly Stale[] = ['page', 'counts', 'open', 'charts', 'activity', 'graph'];
/** A status: other tasks move with it, and totals. */
const REACHES_OTHERS: readonly Stale[] = [...BLOCKER, 'reports', 'triage'];
/** A whole task, or its title and project: its notes are found under those. */
const WHOLE_TASK: readonly Stale[] = [...REACHES_OTHERS, 'memory'];
const NOTES: readonly Stale[] = ['notes', 'activity'];
/** A project's tasks join or leave every list, count and chart (D215). */
const WHOLE_PROJECT: readonly Stale[] = ['projects', 'page', 'counts', 'charts', 'activity', 'reports'];
/** The open task's pane names the documents it is linked to. */
const DOCUMENT: readonly Stale[] = ['open', 'activity', 'memory', 'graph'];
/** A link: also the one that says which task a proposal was found on. */
const LINKED: readonly Stale[] = [...DOCUMENT, 'triage'];
/** Known, and only the activity panel shows it. */
const LOGGED: readonly Stale[] = ['activity'];

export const STALE_AFTER: Record<string, Record<string, readonly Stale[]>> = {
  task: {
    add: WHOLE_TASK,
    accept: REACHES_OTHERS,
    cancel: REACHES_OTHERS,
    done: REACHES_OTHERS,
    duplicate: REACHES_OTHERS,
    import: WHOLE_TASK,
    modify: WHOLE_TASK,
    reopen: REACHES_OTHERS,
    // The undo of a recurring completion deletes the task it had spawned.
    undo: WHOLE_TASK,
    'dependency.add': BLOCKER,
    'dependency.remove': BLOCKER,
    start: TIMER,
    stop: TIMER,
    adjust_tracked: [...CHARTED, 'reports'],
    // The event names the task a note moved to; the open one may have lost it.
    'annotation.move': ['page', 'open', 'activity', 'memory', 'graph'],
    'annotation.add': ANNOTATED,
    'annotation.remove': ANNOTATED,
    'annotation.update': ANNOTATED,
    'check.add': FIELDS,
    'check.remove': FIELDS,
    'check.set': FIELDS,
    claim: FIELDS,
    release: FIELDS,
    renew: FIELDS,
    takeover: FIELDS,
    'git.ref': FIELDS,
    'tag.add': CHARTED,
    'tag.normalize': CHARTED,
    'tag.remove': CHARTED,
    'token.add': COUNTED,
    'token.correct': COUNTED,
    'token.remove': COUNTED,
    'tokens.attributed': COUNTED,
    // Log lines: neither writes anything on the task.
    briefed: LOGGED,
    reminded: LOGGED,
  },
  project: {
    // A filter that named it was refused until now.
    create: ['projects', 'page', 'activity', 'graph'],
    use: ['projects', 'activity'],
    // The lists leave out an archived project's tasks (D215).
    archive: WHOLE_PROJECT,
    unarchive: WHOLE_PROJECT,
    import: [...WHOLE_PROJECT, 'graph'],
  },
  note: {
    import: NOTES,
    'note.add': NOTES,
    'note.promote': NOTES,
    'note.remove': NOTES,
    'note.update': NOTES,
  },
  doc: {
    'memory.add': ['activity', 'memory', 'graph'],
    'memory.remove': DOCUMENT,
    'memory.update': DOCUMENT,
  },
  link: {
    'link.add': LINKED,
    'link.remove': LINKED,
  },
};

/** What `data` makes out of date; undefined for an op this build does not know. */
export function staleAfter({ entity = 'task', op }: TaskChangedData): readonly Stale[] | undefined {
  const ops = STALE_AFTER[entity];
  return ops !== undefined && Object.hasOwn(ops, op) ? ops[op] : undefined;
}
