import { useLayoutEffect, useRef } from 'react';
import type { FocusEvent } from 'react';

type Control = HTMLElement | SVGElement;

/** Focus the control now at `at`, or the nearest that can take it: one in a closed `<details>` cannot. */
function focusNear(controls: Control[], at: number): boolean {
  return [...controls.slice(at), ...controls.slice(0, at).reverse()].some((control) => {
    control.focus();
    return document.activeElement === control;
  });
}

/**
 * The focus rule of `useRowGrid` (D350) for whatever else is read again under
 * the reader: when the control with the focus goes, the focus goes to the one
 * now in its place, or the last one. With none left it goes to the list, when
 * that takes focus, and else to the screen. Call it from a component that
 * renders with the list and stays when the list makes place for a message.
 */
export function useListFocus<T extends HTMLElement>() {
  const list = useRef<T>(null);
  const held = useRef<{ control: Element; at: number } | null>(null);
  const controls = () => [...(list.current?.querySelectorAll<Control>('button, summary, a[href], input, select, textarea, [tabindex]') ?? [])];
  const hold = (control: Element) => void (held.current = { control, at: controls().indexOf(control as Control) });

  useLayoutEffect(() => {
    const was = held.current;
    if (was === null) return;
    if (was.control.isConnected) return hold(was.control);
    held.current = null;
    if (document.activeElement !== document.body || focusNear(controls(), Math.max(0, was.at))) return;
    (list.current?.matches('[tabindex]') === true ? list.current : document.getElementById('main-content'))?.focus();
  });

  return { list, onFocus: ({ target }: FocusEvent) => hold(target), onBlur: () => void (held.current = null) };
}
