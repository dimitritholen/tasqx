import { createContext, useContext, useEffect, useRef } from 'react';

import { setLayout } from './layout';
import { navigate } from './router';

/**
 * The detail pane as the screens see it (D307): closed by default, opened by
 * Enter on a row or `i`, closed by Esc, and focus goes back to whatever opened
 * it. The shell owns the state; a screen only asks.
 */
export type PaneControl = {
  /** Whether the pane is on screen now (open, and the screen has a subject for it). */
  shown: boolean;
  /** Open the pane; `opener` gets focus back when it closes. */
  open: (opener?: HTMLElement | null) => void;
  close: () => void;
};

export const PaneContext = createContext<PaneControl>({ shown: false, open: () => {}, close: () => {} });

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
