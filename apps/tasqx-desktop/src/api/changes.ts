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
 */
export type Stale = 'page' | 'counts' | 'detail' | 'open' | 'projects' | 'notes';

/** One task's own fields: it may enter, leave or move on the page. */
const FIELDS: readonly Stale[] = ['page', 'detail'];
/** The timer: this task's fields, and what is running. */
const TIMER: readonly Stale[] = ['page', 'counts', 'detail'];
/** A status, a blocker or a whole task: other tasks move with it. */
const REACHES_OTHERS: readonly Stale[] = ['page', 'counts', 'open'];
const NOTES: readonly Stale[] = ['notes'];
/** Known, and nothing this window keeps in step with events shows it. */
const NOTHING: readonly Stale[] = [];

export const STALE_AFTER: Record<string, Record<string, readonly Stale[]>> = {
  task: {
    add: REACHES_OTHERS,
    accept: REACHES_OTHERS,
    cancel: REACHES_OTHERS,
    done: REACHES_OTHERS,
    duplicate: REACHES_OTHERS,
    import: REACHES_OTHERS,
    modify: REACHES_OTHERS,
    reopen: REACHES_OTHERS,
    // The undo of a recurring completion deletes the task it had spawned.
    undo: REACHES_OTHERS,
    'dependency.add': REACHES_OTHERS,
    'dependency.remove': REACHES_OTHERS,
    start: TIMER,
    stop: TIMER,
    adjust_tracked: FIELDS,
    // The event names the task a note moved to; the open one may have lost it.
    'annotation.move': ['page', 'open'],
    'annotation.add': FIELDS,
    'annotation.remove': FIELDS,
    'annotation.update': FIELDS,
    'check.add': FIELDS,
    'check.remove': FIELDS,
    'check.set': FIELDS,
    claim: FIELDS,
    release: FIELDS,
    renew: FIELDS,
    takeover: FIELDS,
    'git.ref': FIELDS,
    'tag.add': FIELDS,
    'tag.normalize': FIELDS,
    'tag.remove': FIELDS,
    'token.add': FIELDS,
    'token.remove': FIELDS,
    'tokens.attributed': FIELDS,
    // Log lines: neither writes anything on the task.
    briefed: NOTHING,
    reminded: NOTHING,
  },
  project: {
    // A filter that named it was refused until now.
    create: ['projects', 'page'],
    use: ['projects'],
    // The lists leave out an archived project's tasks (D215).
    archive: ['projects', 'page', 'counts'],
    unarchive: ['projects', 'page', 'counts'],
    import: ['projects', 'page', 'counts'],
  },
  note: {
    import: NOTES,
    'note.add': NOTES,
    'note.promote': NOTES,
    'note.remove': NOTES,
    'note.update': NOTES,
  },
  doc: {
    'memory.add': NOTHING,
    'memory.remove': NOTHING,
    'memory.update': NOTHING,
  },
  link: {
    'link.add': NOTHING,
    'link.remove': NOTHING,
  },
};

/** What `data` makes out of date; undefined for an op this build does not know. */
export function staleAfter({ entity = 'task', op }: TaskChangedData): readonly Stale[] | undefined {
  const ops = STALE_AFTER[entity];
  return ops !== undefined && Object.hasOwn(ops, op) ? ops[op] : undefined;
}
