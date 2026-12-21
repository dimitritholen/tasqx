import { useEffect, useRef } from 'react';

import { doneFilter } from '../state/history';
import { useNow } from '../state/useNow';
import { setFilter } from './route';

/** An open "Done, last 7 days" list moves on with the day, or it would no longer be the one the sidebar counts (D328). */
export function useDoneWindow(filter: string): void {
  const now = useNow(60_000);
  const window = doneFilter(now);
  const was = useRef(window);
  useEffect(() => {
    if (was.current !== window && filter === was.current) setFilter(window);
    was.current = window;
  }, [filter, window]);
}
