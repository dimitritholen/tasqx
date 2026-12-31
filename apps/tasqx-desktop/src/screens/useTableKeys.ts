import type { KeyboardEvent, RefObject } from 'react';

import type { TaskRow } from '../api/types';
import { usePane } from '../shell/pane';
import { useStore } from '../state/store';
import { choose, isModHeld } from './selecting';
import type { Choice } from './selecting';

const STEPS: Record<string, number> = { j: 1, ArrowDown: 1, k: -1, ArrowUp: -1 };

interface Table {
  rows: TaskRow[];
  rowRefs: RefObject<(HTMLDivElement | null)[]>;
  /** Whether several of its rows can be selected. */
  multiple: boolean;
  onMove: (at: number) => void;
}

/** The keys of a task table, for the row that has the focus. */
export function useTableKeys({ rows, rowRefs, multiple, onMove }: Table): (event: KeyboardEvent<HTMLDivElement>) => void {
  const { store } = useStore();
  const pane = usePane();

  /** Focus and selection move together (one Tab stop), but with Ctrl held only the focus does. */
  function step(event: KeyboardEvent, at: number): void {
    const shift = multiple && event.shiftKey;
    const mod = isModHeld(event);
    const by = STEPS[shift && event.key.length === 1 ? event.key.toLowerCase() : event.key];
    // A letter with Ctrl is the shell's.
    if (by === undefined || (mod && event.key.length === 1)) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(rows.length - 1, at + by));
    onMove(next);
    const choice: Choice = shift ? 'range' : 'one';
    if (!mod) choose(store, rows, next, choice);
    rowRefs.current[next]?.focus();
  }

  /** What a key does to the selection itself; whether it was one of those. */
  function select(event: KeyboardEvent, at: number): boolean {
    const has = store.task.several.get().rows.length > 0;
    if (event.key === ' ') choose(store, rows, at, 'add');
    else if (event.key === 'Escape' && has) store.task.several.clear();
    else return false;
    event.preventDefault();
    // One press does one thing: the pane does not close with it.
    event.stopPropagation();
    return true;
  }

  return (event) => {
    // A chord is the shell's (mod+k), but for the arrows with Ctrl or ⌘ where several can be selected.
    const mod = multiple && isModHeld(event);
    if (event.altKey || ((event.ctrlKey || event.metaKey) && !mod)) return;
    // Only a focused row drives the table; a header's sort button keeps Enter.
    if (!(event.target instanceof HTMLDivElement) || event.target.getAttribute('role') !== 'row') return;
    // Steps start from the row that has focus, wherever the Tab stop is.
    const at = rowRefs.current.indexOf(event.target);
    if (at < 0 || (multiple && !mod && select(event, at))) return;
    if (event.key !== 'Enter') return step(event, at);
    if (mod) return;
    event.preventDefault();
    if (store.task.several.get().rows.length === 0) choose(store, rows, at, 'one');
    // Enter reads the row, or the selection: it opens the pane, and Esc brings focus back here.
    pane.open(event.target);
  };
}
