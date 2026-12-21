import { useEffect, useRef, useState } from 'react';
import type { FormEvent, KeyboardEvent, ReactNode, RefObject } from 'react';

import type { TaskDetail } from '../api/types';
import { paneKey } from '../state/openTask';
import type { PaneText } from '../state/openTask';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { inlineKeys, NotTaken, Refusal, useWrite, useWrites } from './paneWrites';

/** The task pane's text fields (D329): how they send, and how what is in them is never lost. */

/**
 * Text typed for one field of a task, kept in the store until it is sent or
 * dropped. `about` names what it is about, for when that goes first.
 */
export function usePaneText(task: TaskDetail, kind: string, about?: string): [string, (text: string | null) => void] {
  const { state, store } = useStore();
  const name = { id: task.id, shortId: task.short_id, title: task.title };
  return [
    state.paneText[paneKey(task.id, kind)]?.text ?? '',
    (text) => store.task.setText(task.id, kind, text === null || text === '' ? null : { task: name, kind, text, about }),
  ];
}

/**
 * The one text field. Enter sends, Shift+Enter breaks the line and an input
 * method's Enter does neither; in a `block`, where a line break is common,
 * Ctrl+Enter or ⌘Enter sends.
 */
export function PaneInput({
  field,
  label,
  value,
  placeholder,
  enabled,
  block = false,
  rows = block ? 3 : 1,
  paneKey: shortcut,
  onChange,
  onSend,
  children,
}: {
  field: RefObject<HTMLTextAreaElement | null>;
  label: string;
  value: string;
  placeholder?: string;
  enabled: boolean;
  block?: boolean;
  rows?: number;
  /** The one-key command that focuses this field. */
  paneKey?: string;
  onChange: (text: string) => void;
  onSend?: () => void;
  /** What stands at its end: a button, a key. */
  children?: ReactNode;
}) {
  function onKeyDown(event: KeyboardEvent): void {
    if (onSend === undefined || event.key !== 'Enter' || event.nativeEvent.isComposing) return;
    if (block ? !event.ctrlKey && !event.metaKey : event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    onSend();
  }
  return (
    <div className="pane-field" data-off={enabled ? undefined : 'true'}>
      <textarea
        ref={field}
        rows={rows}
        aria-label={label}
        aria-keyshortcuts={shortcut}
        data-pane-key={shortcut}
        placeholder={placeholder}
        value={value}
        readOnly={!enabled}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
      />
      {children}
    </div>
  );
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

/**
 * One field that adds a thing. What was typed is cleared only once the daemon
 * took it, belongs to this task alone, and survives closing the pane, a
 * refresh, an outage and a daemon that no longer takes it.
 */
export function AddField({
  task,
  kind,
  about,
  method,
  label,
  placeholder,
  verb = 'Add',
  send,
  paneKey: shortcut,
  onEscape,
  autoFocus = false,
}: {
  task: TaskDetail;
  kind: string;
  about?: string;
  /** What it calls: the field is read-only while the daemon does not offer it. */
  method: string;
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
  const { store } = useStore();
  const { can, paused } = useWrites();
  const enabled = can(method);
  const [text, setText] = usePaneText(task, kind, about);
  const { busy, error, run } = useWrite(task.id, kind);
  const field = useFieldFocus(autoFocus);
  const form = useRef<HTMLFormElement>(null);

  async function submit(): Promise<void> {
    const value = text.trim();
    if (value === '' || !enabled) return;
    const sent = await run(async () => {
      await send(value);
      // Its button goes with the text: the next one is typed in the field, not wherever focus falls.
      if (form.current?.contains(document.activeElement) === true) field.current?.focus();
      store.task.sent(task.id, kind, text);
    });
    if (!sent && form.current?.contains(document.activeElement) === true) field.current?.focus();
  }

  return (
    <form
      ref={form}
      className="pane-add"
      onKeyDown={onEscape === undefined ? undefined : inlineKeys(onEscape)}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        void submit();
      }}
    >
      <PaneInput
        field={field}
        label={label}
        placeholder={enabled ? placeholder : paused}
        value={text}
        enabled={enabled}
        paneKey={shortcut}
        onChange={setText}
        onSend={() => void submit()}
      >
        {text.trim() !== '' ? (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined}>
            {verb}
          </Button>
        ) : (
          shortcut !== undefined &&
          enabled && (
            <kbd className="kbd" aria-hidden="true">
              {shortcut}
            </kbd>
          )
        )}
      </PaneInput>
      <NotTaken method={method} />
      <Refusal error={error} />
    </form>
  );
}

/** Copies a text and says so for as long as it takes to read. */
export function useCopy(): [said: string, copy: (text: string) => void] {
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (said === '') return;
    const timer = setTimeout(() => setSaid(''), 2000);
    return () => clearTimeout(timer);
  }, [said]);
  return [
    said,
    (text) =>
      void navigator.clipboard.writeText(text).then(
        () => setSaid('Copied'),
        () => setSaid('Could not copy'),
      ),
  ];
}

/** Text whose target is gone: nothing to send it to, and still the reader's to copy or let go. */
export function LeftText({ said, text, onDiscard, children }: { said: string; text: string; onDiscard: () => void; children?: ReactNode }) {
  const [copied, copy] = useCopy();
  return (
    <div className="edit-notice" role="group" aria-label="Unsent text" data-item>
      <p>{said} You typed:</p>
      <p className="pane-ask-quote">{text}</p>
      <div className="edit-buttons">
        {children}
        <Button size="sm" onClick={() => copy(text)}>
          Copy
        </Button>
        <Button size="sm" variant="ghost" onClick={onDiscard}>
          Discard
        </Button>
        <span role="status">{copied}</span>
      </div>
    </div>
  );
}

/** What was typed, on the fields of this task that `mine` picks; not what only stands there unchanged. */
export function typedFor(texts: Record<string, PaneText>, mine: (text: PaneText) => boolean): PaneText[] {
  return Object.values(texts).filter((text) => text.text !== text.base && text.kind !== 'link-kind' && mine(text));
}
