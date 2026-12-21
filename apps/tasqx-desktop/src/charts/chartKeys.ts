import { useSyncExternalStore } from 'react';

/** Whether a chart has focus and so takes the arrow keys: the key strip offers them only then (D328). */
let focused = false;
const listeners = new Set<() => void>();

export function setChartKeys(next: boolean): void {
  if (next === focused) return;
  focused = next;
  for (const listener of [...listeners]) listener();
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};
export const useChartKeys = (): boolean => useSyncExternalStore(subscribe, () => focused);
