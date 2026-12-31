import { useLayoutEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';

import type { TaskRow } from '../api/types';

/** The row that had the focus last, in the list as it was then. */
interface Last {
  at: number;
  rows: TaskRow[];
}

/** Where that row is now, or the nearest one that is left: the next, else the one before. */
function placeIn(rows: TaskRow[], { at, rows: was }: Last): number {
  const near = [...was.slice(at), ...was.slice(0, at).reverse()];
  const now = new Map(rows.map((row, index) => [row.short_id, index]));
  const left = near.find((row) => now.has(row.short_id));
  return left === undefined ? Math.min(at, rows.length - 1) : now.get(left.short_id)!;
}

/**
 * An event can take the focused row off the list (D307). The browser then
 * drops focus on the body, where no list key works: it goes to the nearest row
 * instead, or to the screen when none is left.
 */
export function useLastRow(rows: TaskRow[], rowRefs: RefObject<(HTMLDivElement | null)[]>) {
  const [last, setLast] = useState<Last>({ at: 0, rows: [] });
  const held = useRef<number | null>(null);
  const place = placeIn(rows, last);
  useLayoutEffect(() => {
    if (held.current === null || rows.some((row) => row.short_id === held.current)) return;
    held.current = null;
    if (document.activeElement !== document.body) return;
    (rowRefs.current[place] ?? document.getElementById('main-content'))?.focus();
  }, [place, rowRefs, rows]);
  return {
    place,
    onFocus: (at: number) => {
      held.current = rows[at]!.short_id;
      setLast({ at, rows });
    },
    onBlur: () => void (held.current = null),
  };
}
