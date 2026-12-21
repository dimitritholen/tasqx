import { useSyncExternalStore } from 'react';

import type { KeyHint } from '../shell/KeyStrip';

/** The chart that has the focus and what its arrow keys move: the key strip offers them only then (D328). */
let focused: { chart: string; keys: KeyHint[] } | null = null;
const listeners = new Set<() => void>();

function set(next: typeof focused): void {
  focused = next;
  for (const listener of [...listeners]) listener();
}

export const takeChartKeys = (chart: string, keys: KeyHint[]): void => set({ chart, keys });

/** Only the chart that holds the keys can give them up: another may have taken them since. */
export const leaveChartKeys = (chart: string): void => {
  if (focused?.chart === chart) set(null);
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};
export const useChartKeys = (): KeyHint[] | undefined => useSyncExternalStore(subscribe, () => focused?.keys);
