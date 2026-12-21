import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

import { isTauri } from '../platform';

/**
 * The close of the window (D336). In the app the page is asked first, and may
 * show a question of its own; in a browser only the browser can ask, in its
 * own words. A page that fails or hangs holds nothing: the first closes, and
 * for the second the host stops waiting (`src-tauri/src/closing.rs`).
 */
export interface CloseGuard {
  /** Whether something would be lost. */
  holds: () => boolean;
  /** Put the question on screen. */
  ask: () => void;
}

const holdsNow = ({ holds }: CloseGuard): boolean => {
  try {
    return holds();
  } catch {
    // A page that cannot tell what is typed cannot ask about it either.
    return false;
  }
};

/** Ask `guard` at every close; the answer takes it away again. */
export function guardClose(guard: CloseGuard): () => void {
  if (!isTauri()) {
    const onLeave = (event: BeforeUnloadEvent) => {
      if (holdsNow(guard)) event.preventDefault();
    };
    window.addEventListener('beforeunload', onLeave);
    return () => window.removeEventListener('beforeunload', onLeave);
  }
  // Not prevented, the window is destroyed by Tauri's own half of this.
  const listening = getCurrentWindow().onCloseRequested((event) => {
    if (!holdsNow(guard)) return;
    event.preventDefault();
    guard.ask();
  });
  return () => void listening.then((off) => off(), () => undefined);
}

/** The question is on screen: the host brings the window forward and waits for the reader. */
export function closeAsked(): void {
  void invoke('close_asked').catch(() => undefined);
}

/** The reader wants it closed. Answers false when it was refused: the window is still there, and still guarded. */
export function closeWindow(): Promise<boolean> {
  return getCurrentWindow()
    .destroy()
    .then(
      () => true,
      () => false,
    );
}
