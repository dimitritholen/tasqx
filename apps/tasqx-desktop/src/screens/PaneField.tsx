import { useRef } from 'react';
import type { FormEvent, KeyboardEvent, ReactNode, RefObject } from 'react';

import type { TaskDetail } from '../api/types';
import { paneKey } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { focusBack, inlineKeys, useFieldFocus } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** The task pane's text fields (D329): how they send, and how what is in them is never lost. */

/**
 * Text typed for one field of a task, kept in the store until it is sent or
 * dropped. `about` names what it is about, for when that goes first; `rev` is
 * the revision its writer had read, where that matters.
 */
export function usePaneText(task: TaskDetail, kind: string, about?: string, rev?: number): [string, (text: string | null) => void] {
  const { state, store } = useStore();
  const name = { id: task.id, shortId: task.short_id, title: task.title };
  return [
    state.paneText[paneKey(task.id, kind)]?.text ?? '',
    (text) => store.fields.setText(task.id, kind, text === null || text === '' ? null : { task: name, kind, text, about, rev }),
  ];
}

export interface PaneInputProps {
  field: RefObject<HTMLTextAreaElement | null>;
  label: string;
  value: string;
  placeholder?: string;
  enabled: boolean;
  block?: boolean;
  rows?: number;
  /** The one-key command that focuses this field. */
  shortcut?: string;
  onChange: (text: string) => void;
  onSend?: () => void;
  /** What stands at its end: a button, a key. */
  children?: ReactNode;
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
  shortcut,
  onChange,
  onSend,
  children,
}: PaneInputProps) {
  function onKeyDown(event: KeyboardEvent): void {
    if (onSend === undefined || event.key !== 'Enter' || event.nativeEvent.isComposing) return;
    if (block ? !event.ctrlKey && !event.metaKey : event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    // Held down it is still the one press.
    if (!event.repeat) onSend();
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

export interface AddFieldProps {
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
  shortcut?: string;
  /** Close the field; without it Esc leaves the field as any text field (D307). */
  onEscape?: () => void;
  autoFocus?: boolean;
}

/** What is typed in it and the one write that sends it. */
function useAdding({ task, kind, about, method, send, autoFocus }: AddFieldProps) {
  const { can, paused } = useWrites();
  const enabled = can(method);
  const [text, setText] = usePaneText(task, kind, about);
  const { busy, error, run } = useWrite(task.id, kind);
  const field = useFieldFocus(autoFocus === true);
  const form = useRef<HTMLFormElement>(null);

  async function submit(): Promise<void> {
    const value = text.trim();
    if (value === '' || !enabled) return;
    const sent = await run(async () => {
      await send(value);
      // Its button goes with the text: the next one is typed in the field, not wherever focus falls.
      focusBack(form, field);
    });
    if (!sent) focusBack(form, field);
  }
  return { enabled, paused, text, setText, busy, error, field, form, submit };
}

/**
 * One field that adds a thing. What was typed is cleared only once the daemon
 * took it, belongs to this task alone, and survives closing the pane, a
 * refresh, an outage and a daemon that no longer takes it.
 */
export function AddField(props: AddFieldProps) {
  const { shortcut, onEscape } = props;
  const { enabled, paused, text, setText, busy, error, field, form, submit } = useAdding(props);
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
        label={props.label}
        placeholder={enabled ? props.placeholder : paused}
        value={text}
        enabled={enabled}
        shortcut={shortcut}
        onChange={setText}
        onSend={() => void submit()}
      >
        {text.trim() !== '' ? (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined}>
            {props.verb ?? 'Add'}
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
      <NotTaken method={props.method} />
      <Refusal error={error} />
    </form>
  );
}
