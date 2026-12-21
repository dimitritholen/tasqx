/**
 * Open is one word on every screen (D328): neither closed nor still a proposal
 * (D238). The tiles, the filters and the charts all read it from here.
 */
export const OPEN_STATUSES: readonly string[] = ['pending', 'active', 'backlog'];

export const isOpen = (task: { status: string }): boolean => OPEN_STATUSES.includes(task.status);

/** Blocked as `@blocked` has it (D238): a proposal that waits for a task waits in triage. */
export const isBlocked = (task: { status: string; blocked: boolean }): boolean => task.blocked && isOpen(task);

/** What a task still waits for: a proposal holds up what depends on it too. */
export const isUnfinished = (task: { status: string }): boolean => task.status !== 'done' && task.status !== 'cancelled';

const NO_PROJECT = '(no project)';

/** What a project is called, and what the tasks without one are. A project may have any name: one that has that name is quoted, and none of these is a key. */
export const projectName = (project: string | null): string => (project === NO_PROJECT ? `“${project}”` : (project ?? NO_PROJECT));
