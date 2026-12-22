import { useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent as ReactKeyboardEvent, RefObject } from 'react';

/** How far a key moves in a list. */
const STEPS: Record<string, number> = { j: 1, ArrowDown: 1, k: -1, ArrowUp: -1 };

interface Enter {
  keys: string[];
  run: (at: number) => void;
  /** Where j and k select as well as move: what a step does. */
  move?: (at: number) => void;
  /** The key of the selected row: while it is in the list that is the stop. */
  selected?: string;
}

/** The row that has the focus. When it goes, its focus goes to the row now in its place. */
function useHeldFocus(refs: RefObject<(HTMLDivElement | null)[]>, keys: string[]) {
  const held = useRef<{ key: string; at: number } | null>(null);
  useLayoutEffect(() => {
    const was = held.current;
    if (was === null) return;
    const at = keys.indexOf(was.key);
    if (at >= 0) {
      was.at = at;
      return;
    }
    held.current = null;
    if (document.activeElement !== document.body) return;
    (refs.current[Math.min(was.at, keys.length - 1)] ?? document.getElementById('main-content'))?.focus();
  }, [keys, refs]);
  return held;
}

/**
 * The one Tab stop of a list and its keys, for a list that is read again while
 * the reader is in it. The stop is a row and not a place: rows that come in
 * over it leave it where it is, and one that goes gives its focus to the row
 * now in its place (D307).
 */
export function useRowGrid(keys: string[], enter: Enter) {
  const refs = useRef<(HTMLDivElement | null)[]>([]);
  const [stop, setStop] = useState({ key: '', at: 0 });
  const held = useHeldFocus(refs, keys);
  const chosen = enter.selected === undefined ? -1 : keys.indexOf(enter.selected);
  const found = chosen >= 0 ? chosen : keys.indexOf(stop.key);
  const index = found >= 0 ? found : Math.min(stop.at, keys.length - 1);

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    // A chord with Ctrl, ⌘ or Alt is the shell's (mod+k), never a list step.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (!(event.target instanceof HTMLElement) || event.target.getAttribute('role') !== 'row') return;
    const step = STEPS[event.key];
    if (step === undefined && !enter.keys.includes(event.key)) return;
    event.preventDefault();
    // From the row that has the focus: a selection follows it a moment later.
    const from = refs.current.indexOf(event.target as HTMLDivElement);
    if (step === undefined) return enter.run(from);
    const to = Math.max(0, Math.min(keys.length - 1, from + step));
    refs.current[to]?.focus();
    if (to !== from) enter.move?.(to);
  }

  const row = (at: number) => ({
    ref: (node: HTMLDivElement | null) => {
      refs.current[at] = node;
    },
    tabIndex: at === Math.max(index, 0) ? 0 : -1,
    onFocus: () => setStop((held.current = { key: keys[at] ?? '', at })),
    onBlur: () => void (held.current = null),
  });
  return { refs, row, onKeyDown };
}
