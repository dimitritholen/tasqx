import { ApiError } from '../api/envelope';
import type { TaskDetail, TaskRow } from '../api/types';
import { otherHolder } from './stalled';

/** What a write was decided on, and what is said when that is not how it is any more (D329, D368). */
export interface Guard {
  /** The task whose revision the daemon compares. */
  id: string;
  rev: number;
  /** Whether a newer copy still holds what the reader saw: then the write goes ahead on it. */
  same: (now: TaskDetail) => boolean;
  /** Why it was refused, from the copy as it is now; null when that could not be read. */
  says?: (now: TaskDetail | null) => string;
  /** Throws when the reader has taken it back: asked right before each time it is sent. */
  still?: () => void;
}

/** A guard on the part of `task` the reader was shown. */
export function guardOn(task: TaskDetail, seen: (task: TaskDetail) => string | undefined, still?: () => void): Guard {
  const shown = seen(task);
  return { id: task.id, rev: task._rev, same: (now) => shown !== undefined && seen(now) === shown, still };
}

/** A guard on all of `task`: whatever changed since it was read refuses the write, and only the reader sends it again (D353). */
export const guardOnAll = (task: TaskDetail): Guard => ({ id: task.id, rev: task._rev, same: () => false });

const NOT_DONE: Record<string, string> = {
  'task.done': 'Not marked done',
  'task.start': 'Not started',
  'task.stop': 'Not stopped',
  'task.reopen': 'Not reopened',
};

const isClosed = (status: string) => status === 'done' || status === 'cancelled';

/** How the task stands now that it did not when the reader saw it as `was`. */
function statusNow(was: string, now: string): string {
  if (isClosed(now)) return `it is ${now} already`;
  if (now === 'active') return 'it is running now';
  if (now !== 'pending') return `its status is ${now} now`;
  if (was === 'active') return 'it is not running any more';
  return isClosed(was) ? 'it is open again' : 'it is pending now';
}

/** What of `row`'s status and claim is another one in `now`, in words. */
function standingChanges({ status, claimed_by: claim }: TaskRow, now: TaskDetail): string[] {
  const changes = now.status === status ? [] : [statusNow(status, now.status)];
  const holder = now.claimed_by ?? null;
  if (claim === undefined || holder === claim) return changes;
  return [...changes, holder === null ? `the claim of ${claim} has ended` : `${holder} has claimed it`];
}

/**
 * A guard on how `row` stood where `method` was pressed: its status, and whose
 * it is (D368). Rows of a daemon that was asked without the claim say nothing of that.
 */
export function guardOnStanding(row: TaskRow, method: string): Guard {
  const says = (now: TaskDetail | null): string => {
    const changes = now === null ? [] : standingChanges(row, now);
    const why = changes.length === 0 ? 'it changed since you saw it' : changes.join(', and ');
    // Another status has other buttons, and the daemon keeps a claimed task for who claimed it.
    const isFree = changes.length > 0 && now?.status === row.status && now.claimed_by == null;
    const again = isFree ? ' Press it again if you still want to.' : '';
    return `${NOT_DONE[method] ?? 'Not saved'}: ${why}.${again}`;
  };
  return { id: row.id, rev: row._rev, same: (now) => standingChanges(row, now).length === 0, says };
}

/** The same for a yes to going past the claim `row` names (D376): one that has ended is no reason to stop, one of somebody else is. */
export function guardOnClaim(row: TaskRow, method: string): Guard {
  const guard = guardOnStanding(row, method);
  return { ...guard, same: (now) => guard.same(now) || (now.status === row.status && now.claimed_by == null) };
}

/** The write was refused as the task is not what the reader decided on. It is said in words, so without its code. */
export class ChangedError extends ApiError {
  constructor(
    guard: Guard,
    readonly now: TaskDetail | null,
  ) {
    super('conflict', guard.says?.(now) ?? `It changed since you saw it.${now === null ? '' : ' This is how it is now.'}`);
  }
}

/** Only the claim of somebody else is in the way of a press: the reader is asked whether to go ahead (D376). */
export class ClaimedError extends ApiError {
  constructor(
    /** What was pressed, with the claim that is in the way: that one and no other is what a yes goes past. */
    readonly row: TaskRow & { claimed_by: string },
    readonly method: string,
  ) {
    super('conflict', `${row.claimed_by} is working on it.`);
  }
}

/** `err`, or the question it comes down to: `row` still stands as it was pressed, and somebody else has it. */
export function claimInTheWay(row: TaskRow, method: string, err: unknown): unknown {
  if (err instanceof ChangedError) {
    const { now } = err;
    const holder = now === null || now.status !== row.status ? null : otherHolder(now);
    return holder === null ? err : new ClaimedError({ ...row, claimed_by: holder, _rev: now!._rev }, method);
  }
  const attached = err instanceof ApiError ? (err.data?.['data'] as { claimed_by?: unknown } | null | undefined) : undefined;
  return typeof attached?.claimed_by === 'string' ? new ClaimedError({ ...row, claimed_by: attached.claimed_by }, method) : err;
}

/** Whether the daemon refused the revision, and not for another conflict: only then does it name the current one. */
export function isBehind({ code, data }: ApiError): boolean {
  // `data` is all of the error but its code and message; what the daemon attached is its own `data`.
  const attached = data?.['data'] as { current?: unknown } | null | undefined;
  return code === 'conflict' && typeof attached?.current === 'number';
}
