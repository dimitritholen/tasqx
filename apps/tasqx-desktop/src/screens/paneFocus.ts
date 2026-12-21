import { useEffect, useMemo } from 'react';
import type { RefObject } from 'react';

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
 * `e` and `a` with focus in the pane or on the row of the task it shows; `s`
 * and `d` in the pane too, except on Tasks, whose list answers them already.
 */
export function usePaneKeys(root: RefObject<HTMLElement | null>, task: number): void {
  const { screen } = useRoute();
  const bindings = useMemo(() => {
    const bind = (keys: string, fromRow: boolean) => ({
      keys,
      run: () => {
        const pane = root.current;
        const active = document.activeElement;
        if (pane === null || active === null) return;
        const here = pane.closest('[data-row-actions]')?.contains(active) === true;
        if (here || (fromRow && active.matches(`[role="row"][data-short-id="${task}"]`))) press(pane, keys);
      },
    });
    return [bind('e', true), bind('a', true), ...(screen === 'tasks' ? [] : [bind('s', false), bind('d', false)])];
  }, [root, screen, task]);
  useShortcuts(bindings);
}
