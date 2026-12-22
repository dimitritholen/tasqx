import { useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, RefObject } from 'react';

import { useRoute } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';

/**
 * Focus and one-key commands inside the task pane (D329, on D307's contract).
 * A control that goes away hands focus to what took its place, and a key is
 * the pane's own button pressed: off when the button is, refused where it is.
 */

const PRESSABLE = 'button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled)';

/** Where the focused control sat: its group, and which of the group's items it belonged to. */
type Place = { el: HTMLElement; subject: string | undefined; group: string | null; at: number };

function items(group: Element): Element[] {
  return [...group.querySelectorAll('[data-item]')];
}

function placeOf(pane: HTMLElement, el: HTMLElement): Place {
  const group = el.closest<HTMLElement>('[data-focus-group]');
  const item = el.closest('[data-item]');
  return {
    el,
    subject: pane.dataset['subject'],
    group: group?.dataset['focusGroup'] ?? null,
    at: group === null || item === null ? -1 : items(group).indexOf(item),
  };
}

/** What stands where `place` was: the item now there, its group, or the title of the task now shown. */
function successor(pane: HTMLElement, place: Place): HTMLElement {
  const title = pane.querySelector<HTMLElement>('[data-focus="title"]') ?? pane;
  if (place.subject !== pane.dataset['subject'] || place.group === null) return title;
  const group = pane.querySelector(`[data-focus-group="${place.group}"]`);
  if (group === null) return title;
  const rows = items(group);
  const row = place.at < 0 ? undefined : rows[Math.min(place.at, rows.length - 1)];
  return row?.querySelector<HTMLElement>(PRESSABLE) ?? group.querySelector<HTMLElement>(PRESSABLE) ?? title;
}

/**
 * A focused control that is removed or disabled (its item was deleted here or
 * elsewhere, a link opened another task, the daemon went away) drops focus on
 * the body, where no key works. This puts it on what stands there now.
 */
export function useFocusKeeper(root: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const pane = root.current;
    if (pane === null) return;
    let last: Place | null = null;
    const outside = (target: EventTarget | null) => !(target instanceof HTMLElement) || !pane.contains(target);
    const onFocusIn = (event: FocusEvent): void => {
      last = outside(event.target) ? null : placeOf(pane, event.target as HTMLElement);
    };
    // A press elsewhere is the reader leaving, not a control vanishing.
    const onPointerDown = (event: PointerEvent): void => {
      if (outside(event.target)) last = null;
    };
    const observer = new MutationObserver(() => {
      if (last === null || (last.el.isConnected && !last.el.matches(':disabled'))) return;
      const place = last;
      const active = document.activeElement;
      last = null;
      if (active !== null && active !== document.body && active !== place.el) return;
      successor(pane, place).focus();
    });
    document.addEventListener('focusin', onFocusIn);
    document.addEventListener('pointerdown', onPointerDown, true);
    observer.observe(pane, { childList: true, subtree: true, attributes: true, attributeFilter: ['disabled'] });
    return () => {
      document.removeEventListener('focusin', onFocusIn);
      document.removeEventListener('pointerdown', onPointerDown, true);
      observer.disconnect();
    };
  }, [root]);
}

/** Press, or for a field focus, the control in `subject` that carries `key`. */
function press(subject: Element, key: string): void {
  const control = subject.querySelector<HTMLElement>(`[data-pane-key="${key}"]`);
  if (control === null || control.matches(':disabled')) return;
  if (control instanceof HTMLButtonElement) control.click();
  else control.focus();
}

/** With focus in the pane, press its button for `key`; false when focus is not there. */
export function pressPaneKey(key: string): boolean {
  const subject = document.activeElement?.closest('[data-row-actions]')?.querySelector('[data-task-subject]');
  if (subject == null) return false;
  press(subject, key);
  return true;
}

/**
 * `e` and `a`, and on a proposal `y`, `x` and `u`, with focus in the pane or on the row of the task it shows; `s`
 * and `d` in the pane too, except on Tasks, whose list answers them already.
 */
export function usePaneKeys(root: RefObject<HTMLElement | null>, task: string): void {
  const { screen } = useRoute();
  const bindings = useMemo(() => {
    const bind = (keys: string, fromRow: boolean) => ({
      keys,
      run: (event: globalThis.KeyboardEvent) => {
        // Held down it is still the one press: the next task is not what it was for.
        if (event.repeat) return;
        const pane = root.current;
        const active = document.activeElement;
        if (pane === null || active === null) return;
        const here = pane.closest('[data-row-actions]')?.contains(active) === true;
        if (here || (fromRow && active.matches(`[role="row"][data-task-id="${task}"]`))) press(pane, keys);
      },
    });
    return [...['e', 'a', 'y', 'x', 'u'].map((key) => bind(key, true)), ...(screen === 'tasks' ? [] : [bind('s', false), bind('d', false)])];
  }, [root, screen, task]);
  useShortcuts(bindings);
}

/** Ctrl, ⌘ or Alt is held: the window's or the system's key, never one of ours (D307). */
function isChord(event: KeyboardEvent): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

/**
 * The keys of a form or a question that opened in place, for all of it and not
 * only its text field: Esc dismisses it alone, and a bare letter on one of its
 * buttons is not a command for the task behind it.
 */
export function inlineKeys(onEscape: () => void): (event: KeyboardEvent) => void {
  return (event) => {
    if (event.key === 'Tab' || isChord(event)) return;
    event.stopPropagation();
    if (event.key === 'Escape') onEscape();
  };
}

/** To a form's field, if the focus is in that form: what had it may go with the text. */
export function focusBack(form: RefObject<HTMLElement | null>, field: RefObject<HTMLElement | null>): void {
  if (form.current?.contains(document.activeElement) === true) field.current?.focus();
}

/** The press that opened something. */
export type Press = { currentTarget: HTMLButtonElement };

export interface Disclosure {
  open: boolean;
  /** Opened by a press, not found open: only then does it take focus. */
  byHand: boolean;
  /** For the button it goes back to if it was found open. */
  opener: RefObject<HTMLButtonElement | null>;
  /** With the press, focus goes back to the button that was pressed. */
  toggle: (press?: Press) => void;
  close: () => void;
}

/** A thing that opens in place from a button: Esc or Close shuts it and focus goes back to the button. */
export function useDisclosure(initial = false): Disclosure {
  const [{ open, byHand }, set] = useState({ open: initial, byHand: false });
  const opener = useRef<HTMLButtonElement>(null);
  return {
    open,
    byHand,
    opener,
    toggle: (press) => {
      if (press !== undefined) opener.current = press.currentTarget;
      set((was) => ({ open: !was.open, byHand: true }));
    },
    close: () => {
      set({ open: false, byHand: false });
      opener.current?.focus();
    },
  };
}

/** Focus `field`, at the end of what is in it, once its form was opened by hand. */
export function useFieldFocus(wanted: boolean): RefObject<HTMLTextAreaElement | null> {
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!wanted || field.current === null) return;
    field.current.focus();
    field.current.setSelectionRange(field.current.value.length, field.current.value.length);
  }, [wanted]);
  return field;
}
