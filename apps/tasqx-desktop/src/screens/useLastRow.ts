import { useLayoutEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';

import type { TaskRow } from '../api/types';

/** The row that had the focus last, in the list as it was then. */
type Last = { at: number; rows: TaskRow[] };

const NEXT_PAGE = -1;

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
 * instead, or to the screen when none is left. A page that goes with its last
 * row makes place for the one before it: then it goes on to the last row there.
 */
export function useLastRow(rows: TaskRow[], rowRefs: RefObject<(HTMLDivElement | null)[]>, total: number) {
  const [last, setLast] = useState<Last>({ at: 0, rows: [] });
  /** The row that has the focus, or `NEXT_PAGE`: one on the page that is on its way. */
  const held = useRef<number | null>(null);
  const known = last.rows.length > 0;
  const pageWent = known && rows.length === 0 && total > 0;
  if (pageWent && last.at !== Infinity) setLast({ at: Infinity, rows: last.rows });
  const place = placeIn(rows, last);
  useLayoutEffect(() => {
    if (pageWent) held.current = NEXT_PAGE;
    if (held.current === null || rows.some((row) => row.short_id === held.current)) return;
    if (!pageWent) held.current = null;
    const main = document.getElementById('main-content');
    // The reader may have gone to a field or a dialog since.
    if (document.activeElement !== document.body && document.activeElement !== main) return;
    (rowRefs.current[place] ?? main)?.focus();
  }, [pageWent, place, rowRefs, rows]);
  const row = (at: number) => ({
    isLast: known && at === place,
    onFocus: () => {
      held.current = rows[at]!.short_id;
      setLast({ at, rows });
    },
    onBlur: () => void (held.current = null),
  });
  return { place, row };
}
