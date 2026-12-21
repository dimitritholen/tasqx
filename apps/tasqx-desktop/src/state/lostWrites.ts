import type { DashboardState } from './store';

/** What is known of a write that got no answer: under which key it is kept, and what it was in words. */
export interface LostWrite {
  key: string;
  /** `true` for a write of the task whose uuid is the key: that is named by its title. */
  what: true | string;
}

const ADDED: Record<string, string> = { 'task.add': 'a new task', 'note.add': 'a note', 'memory.add': 'a memory document', 'link.add': 'a link' };
const CHANGED: Record<string, string> = { note: 'a note', memory: 'a memory document' };

/** Any write, by what it was sent with. A new method is known too, only less exactly. */
export function lostWrite({ notes, selectedNote }: DashboardState, method: string, params: Record<string, unknown>): LostWrite {
  if (typeof params['ref'] === 'string') return { key: params['ref'], what: true };
  const id = typeof params['id'] === 'string' ? params['id'] : method;
  const added = ADDED[method];
  if (added !== undefined) return { key: method, what: added };
  const note = [selectedNote, ...notes.data.notes].find((each) => each?.id === id);
  const thing = note ? `note #${note.short_id}` : CHANGED[method.split('.', 1)[0]!];
  return { key: id, what: thing === undefined ? 'a change' : `a change to ${thing}` };
}
