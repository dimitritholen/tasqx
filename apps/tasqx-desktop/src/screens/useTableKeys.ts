import type { KeyboardEvent, RefObject } from 'react';

import type { TaskRow } from '../api/types';
import { usePane } from '../shell/pane';
import { useStore } from '../state/store';
import { setSelection } from './route';

const STEPS: Record<string, number> = { j: 1, ArrowDown: 1, k: -1, ArrowUp: -1 };

interface Table {
  rows: TaskRow[];
  rowRefs: RefObject<(HTMLDivElement | null)[]>;
  onMove: (at: number) => void;
}

/** The keys of a task table, for the row that has the focus. */
export function useTableKeys({ rows, rowRefs, onMove }: Table): (event: KeyboardEvent<HTMLDivElement>) => void {
  const { sel } = useStore().state.route;
  const pane = usePane();

  /** Focus and selection move together (one Tab stop). */
  function step(event: KeyboardEvent, at: number): void {
    const by = STEPS[event.key];
    if (by === undefined) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(rows.length - 1, at + by));
    onMove(next);
    const row = rows[next];
    if (row !== undefined && row.short_id !== sel) setSelection(row.short_id);
    rowRefs.current[next]?.focus();
  }

  return (event) => {
    // A chord with Ctrl, ⌘ or Alt is the shell's (mod+k), never a list step.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    // Only a focused row drives the table; a header's sort button keeps Enter.
    if (!(event.target instanceof HTMLDivElement) || event.target.getAttribute('role') !== 'row') return;
    // Steps start from the row that has focus, wherever the Tab stop is.
    const at = rowRefs.current.indexOf(event.target);
    if (at < 0) return;
    if (event.key !== 'Enter') return step(event, at);
    event.preventDefault();
    const row = rows[at];
    if (row === undefined) return;
    setSelection(row.short_id);
    // Enter reads the row: it opens the pane, and Esc brings focus back here.
    pane.open(event.target);
  };
}
