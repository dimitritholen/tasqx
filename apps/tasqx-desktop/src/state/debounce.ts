/** One burst of events costs one read of each thing it made out of date. */
export const REFRESH_DEBOUNCE_MS = 300;
/** Events that never pause may not hold a refresh off for longer than this. */
export const REFRESH_MAX_WAIT_MS = 2000;

/**
 * One trailing-edge debounce: a burst of calls runs `fn` once,
 * REFRESH_DEBOUNCE_MS after the last, or REFRESH_MAX_WAIT_MS after the first
 * when the calls keep coming.
 */
export function debounced(fn: () => void): { call: () => void; cancel: () => void } {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last: ReturnType<typeof setTimeout> | undefined;
  const cancel = (): void => {
    clearTimeout(timer);
    clearTimeout(last);
    last = undefined;
  };
  const run = (): void => {
    cancel();
    fn();
  };
  const call = (): void => {
    clearTimeout(timer);
    timer = setTimeout(run, REFRESH_DEBOUNCE_MS);
    last ??= setTimeout(run, REFRESH_MAX_WAIT_MS);
  };
  return { call, cancel };
}
