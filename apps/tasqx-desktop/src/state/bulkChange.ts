import { typedDate } from './due';

/** A change of several tasks (D397): what the form asks for, and how the question says it. */

export interface BulkChange {
  method: 'task.done' | 'task.cancel' | 'task.modify' | 'tag.add' | 'tag.remove';
  params: { set?: Record<string, string | null>; tags?: string[] };
}

/** Whom the form over the selection and its writes belong to. */
export const BULK = 'task.bulk';

export const DONE: BulkChange[] = [{ method: 'task.done', params: {} }];
export const CANCEL: BulkChange[] = [{ method: 'task.cancel', params: {} }];

/** What the form holds, as it is read back before the window closes. Empty is what stays as it is; the tags to remove have a space between them. */
export type BulkFields = Record<'project' | 'priority' | 'due' | 'add' | 'remove', string>;

export const UNCHANGED: BulkFields = { project: '', priority: '', due: '', add: '', remove: '' };

/** The choice that clears a field, which is another one than to leave it. */
export const NONE = 'none';

/** A name is kept in quotes: no name reads as none, and the spaces in it stay. */
export const quoted = (name: string): string => `“${name}”`;
export const unquoted = (kept: string): string => kept.slice(1, -1);

export const tickedTags = (kept: string): string[] => kept.split(' ').filter((tag) => tag !== '');

/** `+a b` → `a`, `b`: a tag has no space in it, and the plus is how one is written. */
export function splitTags(text: string): string[] {
  return text
    .split(/\s+/)
    .map((tag) => tag.replace(/^\+/, ''))
    .filter((tag) => tag !== '');
}

/** What was chosen, as changes. The fields are last: an undo names the change that was written last. */
export function changesOf({ project, priority, due, add, remove }: BulkFields, common: string[]): BulkChange[] {
  const set: Record<string, string | null> = {};
  if (project !== '') set['project'] = project === NONE ? null : unquoted(project);
  if (priority !== '') set['priority'] = priority === NONE ? null : priority;
  if (due.trim() !== '') set['due'] = due.trim().toLowerCase() === NONE ? null : due.trim();
  const added = splitTags(add);
  // The selection may have changed since the tag was chosen.
  const removed = tickedTags(remove).filter((tag) => common.includes(tag));
  return [
    ...(added.length > 0 ? [{ method: 'tag.add' as const, params: { tags: added } }] : []),
    ...(removed.length > 0 ? [{ method: 'tag.remove' as const, params: { tags: removed } }] : []),
    ...(Object.keys(set).length > 0 ? [{ method: 'task.modify' as const, params: { set } }] : []),
  ];
}

const FIELDS: Record<string, string> = { project: 'Project', priority: 'Priority', due: 'Due' };

/** What a cleared field is called: a project can have the name none. */
export const CLEARED: Record<string, string> = { project: 'No project', priority: 'No priority', due: 'No due date' };

const SPELLED: Record<string, (value: string) => string> = { project: quoted, due: typedDate };

/** `Project: “house”`, `No due date` and `Add +a +b`: each change on a line. */
export function changeLines(changes: BulkChange[]): string[] {
  return changes.flatMap(({ method, params: { set = {}, tags = [] } }) =>
    method === 'task.modify'
      ? Object.entries(set).map(([field, value]) => (value === null ? CLEARED[field]! : `${FIELDS[field]}: ${SPELLED[field]?.(value) ?? value}`))
      : tags.length > 0
        ? [`${method === 'tag.add' ? 'Add' : 'Remove'} ${tags.map((tag) => `+${tag}`).join(' ')}`]
        : [],
  );
}

/** What was changed, by name: `tags, due`. */
export const changedNames = (changes: BulkChange[]): string[] => [...new Set(changes.flatMap(({ params }) => (params.set === undefined ? ['tags'] : Object.keys(params.set))))];
