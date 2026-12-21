import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode, RefObject } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import { paneKey } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { cx } from '../ui/primitives';

/**
 * What every part of the task pane that writes is made of (D329): whether a
 * write is offered and possible now, one write at a time with its refusal in
 * the daemon's words, a section with a place to say what happened, and the
 * keys of a form that opens in place. `PaneField` has the text fields.
 */

/** Whether the connected daemon publishes a method; the UI offers nothing it does not. */
export function useSupports(): (method: string) => boolean {
  const { client } = useConnection();
  return (method) => client.supports(method);
}

/** What each client's daemon last published: a dropped connection forgets it, the pane should not. */
const published = new WeakMap<ApiClient, Map<string, boolean>>();

/**
 * `offers`: show the control. While offline that is what the daemon offered
 * when last seen, so the pane keeps its shape and its controls read as paused.
 * `writable`: the control may be used now. Offline is read-only (D307).
 * `can`: both at once, for a form or a question that was already open when the
 * daemon behind it changed; `paused` says why it cannot.
 */
export function useWrites(): {
  writable: boolean;
  offers: (method: string) => boolean;
  can: (method: string) => boolean;
  paused: string;
} {
  const { client, state } = useConnection();
  const writable = state.status === 'live';
  const offers = (method: string): boolean => {
    let known = published.get(client);
    if (known === undefined) published.set(client, (known = new Map()));
    if (writable) known.set(method, client.supports(method));
    return known.get(method) ?? false;
  };
  return {
    writable,
    offers,
    can: (method) => writable && offers(method),
    paused: writable ? 'This daemon does not take it' : 'Paused while offline',
  };
}

/** Under a form that was open when the daemon behind it changed; the head already says it when it is offline. */
export function NotTaken({ method }: { method: string }) {
  const { writable, offers } = useWrites();
  if (!writable || offers(method)) return null;
  return <p className="pane-hint">The daemon now connected does not take this. What you typed is kept.</p>;
}

/** `code message`, as ErrorState spells it. */
export function Refusal({ error, children }: { error: ApiError | null; children?: ReactNode }) {
  if (error === null && children === undefined) return null;
  return (
    <div className="edit-notice" role="alert">
      {children}
      {error !== null && (
        <p>
          <span className="mono">{error.code}</span> {error.message}
        </p>
      )}
      {error?.code === 'transport_unavailable' && (
        <p>The connection dropped during this write, so it may or may not have landed. Check once it is back.</p>
      )}
    </div>
  );
}

/**
 * One write of a task's field: whether it is out, and the last refusal. Both
 * live in the store, so closing the pane and opening it again neither sends
 * the same thing twice nor loses what the daemon said (D329). A second press
 * while one is out does nothing; the control is not disabled for it, because a
 * disabled control loses keyboard focus.
 */
export function useWrite(
  task: string,
  field: string,
): {
  busy: boolean;
  error: ApiError | null;
  clear: () => void;
  run: (write: () => Promise<void>) => Promise<boolean>;
} {
  const { state, store } = useStore();
  const { busy = false, error = null } = state.paneWrites[paneKey(task, field)] ?? {};
  // A refusal that was on screen has been read; one that came after the pane closed has not.
  useEffect(() => () => store.task.settle(task, field), [field, store, task]);
  return { busy, error, clear: () => store.task.settle(task, field), run: (write) => store.task.once(task, field, write) };
}

/**
 * One block of the pane: its label, an optional count and action, and a line
 * that says what a write did where the row that would have said it is gone.
 */
export function PaneSection({
  name,
  label,
  count,
  action,
  said,
  children,
}: {
  name: string;
  label: string;
  count?: string | number;
  action?: ReactNode;
  said?: ReactNode;
  children: ReactNode;
}) {
  return (
      <section className="pane-s" aria-labelledby={`pane-${name}`} data-focus-group={name}>
        <div className="pane-label">
          <h3>
            <span id={`pane-${name}`}>{label}</span>
            {count !== undefined && <span className="pane-count"> {count}</span>}
          </h3>
          {action}
        </div>
        {children}
        <p className="pane-said" role="status">
          {said}
        </p>
      </section>
  );
}

const EXCERPT = 40;

/** The first line of a text, short enough to name a control by. */
export function excerpt(body: string): string {
  const line = body.trim().split('\n', 1)[0]!;
  return line.length > EXCERPT ? `${line.slice(0, EXCERPT).trimEnd()}…` : line;
}

/**
 * What to add to each name so that no two controls share one: nothing where
 * the excerpt is its own, else its detail (when it was written, its place).
 */
export function tellApart(items: { body: string; detail: string }[]): string[] {
  const names = items.map(({ body }) => excerpt(body));
  const twins = (at: number, all: string[]) => all.indexOf(all[at]!) !== all.lastIndexOf(all[at]!);
  const detailed = items.map(({ detail }, at) => (twins(at, names) ? `, ${detail}` : ''));
  const whole = names.map((name, at) => name + detailed[at]!);
  return detailed.map((extra, at) => (twins(at, whole) ? `${extra}, ${at + 1}` : extra));
}

/** A small icon button on an item; its name says which item. */
export function ItemButton({
  icon,
  label,
  buttonRef,
  opens,
  expanded,
  disabled,
  danger,
  onClick,
}: {
  icon: IconName;
  label: string;
  buttonRef?: RefObject<HTMLButtonElement | null>;
  /** What it opens, for the ••• menu to find it by. */
  opens?: string;
  expanded?: boolean;
  disabled: boolean;
  danger?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      ref={buttonRef}
      type="button"
      className={cx('item-btn', danger && 'item-btn-danger')}
      aria-label={label}
      aria-expanded={expanded}
      data-opens={opens}
      title={label}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} size={14} />
    </button>
  );
}

/** Ctrl, ⌘ or Alt is held: the window's or the system's key, never one of ours (D307). */
export function isChord(event: KeyboardEvent): boolean {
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

/** A thing that opens in place from a button: Esc or Close shuts it and focus goes back to the button. */
export function useDisclosure(initial = false): {
  open: boolean;
  /** Opened by a press, not found open: only then does it take focus. */
  byHand: boolean;
  opener: RefObject<HTMLButtonElement | null>;
  toggle: () => void;
  close: () => void;
} {
  const [{ open, byHand }, set] = useState({ open: initial, byHand: false });
  const opener = useRef<HTMLButtonElement>(null);
  return {
    open,
    byHand,
    opener,
    toggle: () => set((was) => ({ open: !was.open, byHand: true })),
    close: () => {
      set({ open: false, byHand: false });
      opener.current?.focus();
    },
  };
}
