import { useEffect, useRef, useState } from 'react';
import type { FormEvent, KeyboardEvent, ReactNode, RefObject } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, cx } from '../ui/primitives';

/**
 * What every part of the task pane that writes is made of (D329): whether a
 * write is offered and possible now, one write at a time with its refusal in
 * the daemon's words, a section with a place to say what happened, and text
 * fields whose contents outlive the pane.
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
 */
export function useWrites(): { writable: boolean; offers: (method: string) => boolean } {
  const { client, state } = useConnection();
  const writable = state.status === 'live';
  return {
    writable,
    offers: (method) => {
      let known = published.get(client);
      if (known === undefined) published.set(client, (known = new Map()));
      if (writable) known.set(method, client.supports(method));
      return known.get(method) ?? false;
    },
  };
}

export function toError(err: unknown): ApiError {
  return err instanceof ApiError ? err : new ApiError('internal', err instanceof Error ? err.message : String(err));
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
 * A busy flag and the last refusal around one async write. A second press
 * while one is out does nothing; the control is not disabled for it, because
 * a disabled control loses keyboard focus.
 */
export function useWrite(): {
  busy: boolean;
  error: ApiError | null;
  clear: () => void;
  run: (write: () => Promise<void>) => Promise<boolean>;
} {
  const out = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  async function run(write: () => Promise<void>): Promise<boolean> {
    if (out.current) return false;
    out.current = true;
    setBusy(true);
    setError(null);
    try {
      await write();
      return true;
    } catch (err) {
      setError(toError(err));
      return false;
    } finally {
      out.current = false;
      setBusy(false);
    }
  }
  return { busy, error, clear: () => setError(null), run };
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

/** Enough of a text to tell its control from the next one's. */
export function excerpt(body: string): string {
  const line = body.trim().split('\n', 1)[0]!;
  return line.length > EXCERPT ? `${line.slice(0, EXCERPT).trimEnd()}…` : line;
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

/** Text typed in the pane, kept in the store under `key` until it is sent or dropped. */
export function usePaneText(key: string): [string, (text: string | null) => void] {
  const { state, store } = useStore();
  return [state.paneText[key]?.text ?? '', (text) => store.setPaneText(key, text === null ? null : { text })];
}

/** Ctrl, ⌘ or Alt is held: the window's or the system's key, never one of ours (D307). */
export function isChord(event: KeyboardEvent): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

/** Enter sends; Shift+Enter and an input method's Enter do not. */
function sendsOnEnter(event: KeyboardEvent<HTMLElement>): boolean {
  return event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing;
}

/**
 * One field that adds a thing. What was typed is cleared only once the daemon
 * took it, belongs to this task alone, and survives closing the pane, a
 * refresh and an outage.
 */
export function AddField({
  task,
  kind,
  label,
  placeholder,
  verb = 'Add',
  send,
  paneKey,
  onEscape,
  autoFocus,
}: {
  task: number;
  kind: string;
  label: string;
  placeholder: string;
  /** What its button does. */
  verb?: string;
  send: (text: string) => Promise<void>;
  /** The one-key command that focuses this field, shown at its end. */
  paneKey?: string;
  /** Close the field; without it Esc leaves the field as any text field (D307). */
  onEscape?: () => void;
  autoFocus?: boolean;
}) {
  const key = `${task}:${kind}`;
  const { store } = useStore();
  const { writable } = useWrites();
  const [text, setText] = usePaneText(key);
  const { busy, error, run } = useWrite();
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (autoFocus) field.current?.focus();
  }, [autoFocus]);

  async function submit(): Promise<void> {
    const value = text.trim();
    if (value === '' || !writable) return;
    // Typed on while the write was out: that is the next one, so it stays.
    if (await run(() => send(value))) if (store.getState().paneText[key]?.text === text) setText(null);
  }

  return (
    <form
      className="pane-add"
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        void submit();
      }}
    >
      <div className="pane-field" data-off={writable ? undefined : 'true'}>
        <textarea
          ref={field}
          rows={1}
          aria-label={label}
          aria-keyshortcuts={paneKey}
          data-pane-key={paneKey}
          placeholder={writable ? placeholder : 'Paused while offline'}
          value={text}
          readOnly={!writable}
          onChange={(event) => setText(event.target.value === '' ? null : event.target.value)}
          onKeyDown={(event) => {
            if (sendsOnEnter(event)) {
              event.preventDefault();
              void submit();
            } else if (event.key === 'Escape' && onEscape !== undefined) {
              event.stopPropagation();
              onEscape();
            }
          }}
        />
        {text.trim() === '' ? (
          paneKey !== undefined && writable && (
            <kbd className="kbd" aria-hidden="true">
              {paneKey}
            </kbd>
          )
        ) : (
          <Button size="sm" type="submit" disabled={!writable} aria-busy={busy || undefined}>
            {verb}
          </Button>
        )}
      </div>
      <Refusal error={error} />
    </form>
  );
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
