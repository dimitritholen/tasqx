import { useMemo } from 'react';
import type { RefObject } from 'react';

import { useShortcuts } from '../shell/shortcuts';

/**
 * j / k from anywhere outside a list drop focus on its selected row (or the
 * first), so the list can be driven without a Tab or a click first. Once a row
 * has focus the grid's own handler owns j and k; typing in an input never
 * reaches here (a non-global binding is skipped while the user types).
 * `entered` is for a list where moving to a row selects it.
 */
export function useListEntry(rowRefs: RefObject<(HTMLElement | null)[]>, start: () => number, entered?: (at: number) => void): void {
  const bindings = useMemo(() => {
    const enter = (event: KeyboardEvent): void => {
      if (event.target instanceof Element && event.target.closest('[role="grid"]')) return;
      const at = Math.max(0, start());
      rowRefs.current[at]?.focus();
      if (rowRefs.current[at]) entered?.(at);
    };
    return [
      { keys: 'j', run: enter },
      { keys: 'k', run: enter },
    ];
  }, [entered, rowRefs, start]);
  useShortcuts(bindings);
}
