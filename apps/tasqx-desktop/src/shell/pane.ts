import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef } from 'react';
import type { FocusEvent } from 'react';

import { setLayout } from './layout';
import { navigate } from './router';

/**
 * The detail pane as the screens see it (D307): closed by default, opened by
 * Enter on a row or `i`, closed by Esc, and focus goes back to where the reader
 * was beside it. The shell owns the state; a screen only asks.
 */
export type PaneControl = {
  /** Whether the pane is on screen now (open, and the screen has a subject for it). */
  shown: boolean;
  /** Open the pane. An `opener` gets focus back when it closes, unless a row has it after that; null is the open task. Without one it is the row that has or had it. */
  open: (opener?: HTMLElement | null) => void;
  close: () => void;
  /** Give the focus back to where it was beside the pane: the row that had it last, or the nearest that is left. With `toRow` to nothing but a row. */
  back: (toRow?: boolean) => void;
};

export const PaneContext = createContext<PaneControl>({ shown: false, open: () => {}, close: () => {}, back: () => {} });

export function usePane(): PaneControl {
  return useContext(PaneContext);
}

/**
 * The last link in the Esc chain (palette or dialog, text field, pane, then
 * this): what a screen does with an Esc nothing inside it wanted, such as
 * clearing a filter. It returns whether it acted, so one press does one thing.
 */
let fallback: (() => boolean) | null = null;

export function useEscapeFallback(handler: () => boolean): void {
  useEffect(() => {
    fallback = handler;
    return () => {
      if (fallback === handler) fallback = null;
    };
  }, [handler]);
}

export function runEscapeFallback(): boolean {
  return fallback?.() ?? false;
}

/** Puts focus on `target` if it is still on the page; otherwise on `instead`. */
export function restoreFocus(target: Element | null | undefined, instead?: () => HTMLElement | null): void {
  if (target instanceof HTMLElement && target.isConnected) {
    target.focus();
    return;
  }
  instead?.()?.focus();
}

/** The row of the open task, also among several selected ones: that is where a closed pane or a left field gives focus back. */
export function selectedRow(): HTMLElement | null {
  const open = '[role="row"][aria-current="true"]';
  return document.querySelector<HTMLElement>(open) ?? document.querySelector<HTMLElement>('[role="row"][aria-selected="true"]');
}

const ROW = '[role="row"]';

/** The row that had the focus last, or the nearest that is left, which the table marks; else the list's one Tab stop. */
const lastRow = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('#main-content [data-last-row]') ?? document.querySelector<HTMLElement>(`#main-content ${ROW}[tabindex="0"]`);

/** Where the focus was last beside the pane: a row of the list, or what opened the pane. The one place that decides where it goes back to. */
export function useFocusBeside() {
  const beside = useRef<Element | null>(null);
  const back = useCallback((toRow = false) => {
    const was = beside.current;
    const isRow = was?.matches(ROW) === true;
    restoreFocus(toRow && !isRow ? null : was, () => (toRow || isRow ? lastRow() : null) ?? selectedRow() ?? document.getElementById('main-content'));
  }, []);
  const opened = useCallback((from?: HTMLElement | null) => {
    if (from !== undefined) beside.current = from;
    else if (beside.current?.isConnected !== true) beside.current = document.activeElement;
  }, []);
  const onFocus = ({ target }: FocusEvent) => {
    if (target.matches(ROW)) beside.current = target;
  };
  return { back, opened, onFocus };
}

/** When what `isOn` goes, it takes no focus along: what had it `within`, or nothing any more, gives it back to the list. */
export function useBackAtEnd(within: string, isOn = true): void {
  const { back } = usePane();
  useLayoutEffect(() => {
    if (!isOn) return;
    return () => {
      const active = document.activeElement;
      // After this commit: during it React hears no focus event, and the list would not know that it has the focus.
      if (active === null || active === document.body || active.closest(within) !== null) queueMicrotask(() => back(true));
    };
  }, [back, isOn, within]);
}

/**
 * Another store open builds the screen and the pane again (D336), and a focus
 * they held is gone with them: it goes where closing the pane puts it.
 * `switches` counts those openings.
 */
export function useFocusAfterSwitch(switches: number): void {
  const was = useRef(switches);
  useEffect(() => {
    const lost = document.activeElement === null || document.activeElement === document.body;
    if (was.current !== switches && lost) restoreFocus(null, () => selectedRow() ?? document.getElementById('main-content'));
    was.current = switches;
  }, [switches]);
}

/** Put the pane on screen for something chosen in it, also where that was chosen already and the pane then closed. */
export function showPane(): void {
  setLayout({ inspectorOpen: true });
}

/**
 * Follow a link to one task from another screen (a graph node, a memory hit,
 * a note's task): that is asking to read it, so it lands in the open pane. A
 * click in a list opens the row in place instead.
 */
export function openTask(shortId: number): void {
  showPane();
  navigate({ screen: 'tasks', query: { sel: String(shortId) } });
}
