import { useEffect, useState } from 'react';

import { useConnection } from '../api';
import { useStore } from './store';

const clocks = new Set<() => void>();

/** Every clock on screen reads the time now: a moment has passed that changes what is late (D328). */
export function tickClocks(): void {
  for (const tick of [...clocks]) tick();
}

/** The wall clock, re-read every `everyMs`: for countdowns and run times, never for data. */
export function useNow(everyMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const timer = setInterval(tick, everyMs);
    clocks.add(tick);
    return () => {
      clearInterval(timer);
      clocks.delete(tick);
    };
  }, [everyMs]);
  return now;
}

/**
 * When the clock of the page's rows stopped, or null while it runs (D328). It
 * stops once they are not the daemon's last word: at their own read when a
 * later one failed, and offline at the last moment the daemon was heard.
 */
export function usePageStopped(): number | null {
  const { status, offlineSince } = useConnection().state;
  const { tasks, taskPage } = useStore().state;
  if (tasks.error !== null) return taskPage.at;
  return status === 'live' ? null : offlineSince;
}
