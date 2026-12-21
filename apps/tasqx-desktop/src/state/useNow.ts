import { useEffect, useState } from 'react';

import { useConnection } from '../api';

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

/** The clock for what runs while the daemon does: offline it stands at the last moment the daemon was heard (D328). */
export function useLiveNow(everyMs: number): number {
  const now = useNow(everyMs);
  const { status, offlineSince } = useConnection().state;
  return status === 'live' ? now : (offlineSince ?? now);
}
