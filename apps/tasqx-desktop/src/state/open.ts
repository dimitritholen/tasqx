/**
 * Open is one word on every screen (D328): neither closed nor still a proposal
 * (D238). The tiles, the filters and the charts all read it from here.
 */
export const OPEN_STATUSES: readonly string[] = ['pending', 'active', 'backlog'];

export const isOpenStatus = (status: string): boolean => OPEN_STATUSES.includes(status);

export const isOpen = (task: { status: string }): boolean => isOpenStatus(task.status);

/** What a task still waits for: a proposal holds up what depends on it too. */
export const isUnfinished = (task: { status: string }): boolean => task.status !== 'done' && task.status !== 'cancelled';
