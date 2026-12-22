import type { Project } from '../api/types';

/** What happens to a project, in the words the CLI has for it (`render/echo/project.rs`; #106). */

/** A project's tasks: not closed, those of them that are late, and done. */
export interface ProjectCount {
  open: number;
  overdue: number;
  done: number;
}

/** The same before anything is archived: it may not be counted yet, and it may be that it cannot be. */
export type Counted = ProjectCount | 'reading' | 'unreadable';

/** What `project.create`, `.use`, `.archive` and `.unarchive` answer. */
export interface Created {
  name: string;
  default: boolean;
  current_default: string | null;
}
export interface Used {
  name: string;
  previous: string | null;
}
export interface Archived {
  name: string;
  default_cleared: boolean;
  open_tasks: number;
  open_overdue: number;
}
export interface Unarchived {
  name: string;
  open_tasks: number;
}

const openTasks = (count: number) => `${count} open ${count === 1 ? 'task' : 'tasks'}`;

/** `3 open tasks left in it, 1 overdue` */
export const leftIn = (open: number, overdue: number): string => `${openTasks(open)} left in it${overdue > 0 ? `, ${overdue} overdue` : ''}`;

export const createdLine = (made: Created): string =>
  `${made.name} created, ${made.default ? 'now your default project' : `default stays ${made.current_default ?? 'unset'}`}.`;

export const usedLine = ({ name, previous }: Used): string =>
  `${name} now the default${previous === null || previous === '' || previous === name ? '' : `, was ${previous}`}.`;

export function archivedLine({ name, default_cleared, open_tasks, open_overdue }: Archived): string {
  const left = open_tasks > 0 ? ` ${leftIn(open_tasks, open_overdue)}.` : '';
  return `${name} archived.${left} ${default_cleared ? 'It was your default project; Set default on another one sets a new one.' : 'Default unchanged.'}`;
}

/** Not that they are in `next`: one that is planned for later, or blocked, still waits. */
export function unarchivedLine({ name, open_tasks }: Unarchived): string {
  if (open_tasks === 0) return `${name} unarchived.`;
  const [count, their] = open_tasks === 1 ? ['counts', 'its date allows'] : ['count', 'their dates allow'];
  return `${name} unarchived. Its ${openTasks(open_tasks)} ${count} again in the working list, as ${their}.`;
}

/** What the question before an archive says: if any of it changes, it is asked again. */
export const archiveSubject = (project: Project, count: Counted): string =>
  JSON.stringify([project.archived, project.default, ...(typeof count === 'string' ? [count] : [count.open, count.overdue])]);
