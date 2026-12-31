import type { Project } from '../api/types';
import type { DashboardState } from './store';

/** What is known of a write that got no answer: under which key it is kept, and what it was in words. */
export interface LostWrite {
  key: string;
  /** `true` for a write of the task whose uuid is the key: that is named by its title. */
  what: true | string;
}

const ADDED: Record<string, string> = { 'task.add': 'a new task', 'note.add': 'a note', 'memory.add': 'a memory document', 'memory.import': 'an import into memory', 'memory.refresh': 'a refresh of memory from its files', 'link.add': 'a link', 'project.create': 'a new project', 'event.revert': 'an undo', 'event.redo': 'a redo', 'task.bulk': 'a change to several tasks' };
const CHANGED: Record<string, string> = { note: 'a note', memory: 'a memory document' };

/** A write of a project, which has no title or number to be named by. */
export const projectChange = ({ name }: Project): string => `a change to project “${name}”`;

/** Any write, by what it was sent with. A new method is known too, only less exactly. */
export function lostWrite({ notes, projects, selectedNote }: DashboardState, method: string, params: Record<string, unknown>): LostWrite {
  if (typeof params['ref'] === 'string') return { key: params['ref'], what: true };
  const id = typeof params['id'] === 'string' ? params['id'] : method;
  // With an id it is of that one thing.
  const added = id === method ? ADDED[method] : undefined;
  if (added !== undefined) return { key: method, what: added };
  const project = method.startsWith('project.') ? projects.data.find(({ name }) => name === params['name']) : undefined;
  if (project !== undefined) return { key: project.id, what: projectChange(project) };
  const note = [selectedNote, ...notes.data.notes].find((each) => each?.id === id);
  const thing = note ? `note #${note.short_id}` : CHANGED[method.split('.', 1)[0]!];
  return { key: id, what: thing === undefined ? 'a change' : `a change to ${thing}` };
}
