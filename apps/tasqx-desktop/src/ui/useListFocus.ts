import { useLayoutEffect, useRef } from 'react';
import type { FocusEvent } from 'react';

type Control = HTMLElement | SVGElement;

const CONTROLS = 'button, summary, a[href], input, select, textarea, [tabindex]';

const within = <T extends Element>(root: Element | null | undefined, selector: string): T[] => [...(root?.querySelectorAll<T>(selector) ?? [])];

/** Focus the control now at `at`, or the nearest that can take it: one in a closed `<details>` cannot. */
function focusNear(controls: Control[], at: number): boolean {
  return [...controls.slice(at), ...controls.slice(0, at).reverse()].some((control) => {
    control.focus();
    return document.activeElement === control;
  });
}

/** Where the focus is: the control, its place among all of the list, and, with several controls to a row, the row (`data-item`). */
interface Held {
  control: Element;
  at: number;
  item: Element | null;
  itemAt: number;
}

/** Whether the control can still have the focus; in a row with others, one that is disabled hands it on. */
const canKeep = ({ control, item }: Held): boolean => control.isConnected && (item === null || !control.matches(':disabled'));

/**
 * The focus rule of `useRowGrid` (D350) for whatever else is read again under
 * the reader: when the control with the focus goes, the focus goes to the one
 * now in its place, or the last one. With none left it goes to the list, when
 * that takes focus, and else to the screen. Of a row that is a `data-item` the
 * first control takes it: of the same row while that stays, else of the row now
 * in its place. Call it from a component that renders with the list and stays
 * when the list makes place for a message.
 */
export function useListFocus<T extends HTMLElement>() {
  const list = useRef<T>(null);
  const held = useRef<Held | null>(null);
  const items = () => within<Element>(list.current, '[data-item]');
  const hold = (control: Element) => {
    const item = control.closest('[data-item]');
    held.current = { control, at: within<Control>(list.current, CONTROLS).indexOf(control as Control), item, itemAt: item === null ? -1 : items().indexOf(item) };
  };
  const focusNext = ({ at, item, itemAt }: Held): boolean => {
    if (item === null) return focusNear(within(list.current, CONTROLS), Math.max(0, at));
    const row = item.isConnected ? item : (items()[itemAt] ?? items().at(-1));
    return focusNear(within(row, CONTROLS), 0);
  };

  useLayoutEffect(() => {
    const was = held.current;
    if (was === null) return;
    if (canKeep(was)) return hold(was.control);
    held.current = null;
    if (![document.body, was.control].includes(document.activeElement as HTMLElement) || focusNext(was)) return;
    (list.current?.matches('[tabindex]') === true ? list.current : document.getElementById('main-content'))?.focus();
  });

  return { list, onFocus: ({ target }: FocusEvent) => hold(target), onBlur: () => void (held.current = null) };
}
