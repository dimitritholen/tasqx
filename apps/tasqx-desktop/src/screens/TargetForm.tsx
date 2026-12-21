import { useEffect, useRef } from 'react';
import type { ReactNode, RefObject } from 'react';

import type { TaskDetail } from '../api/types';
import type { Match } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import type { Matches } from './findMatches';
import { MatchList, matchesSay } from './MatchList';
import { PaneInput, usePaneText } from './PaneField';
import { focusBack, inlineKeys, useFieldFocus } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { useMatches } from './useMatches';

/**
 * A form that needs another task, document or project (D329): it is named by
 * its id or found by words, shown by its title before anything is sent, and
 * sent by its uuid. A number alone is never sent.
 */

export interface TargetFormProps {
  task: TaskDetail;
  /** The field its text is kept under, and what that is about once it is gone. */
  kind: string;
  about?: string;
  name: string;
  method: string;
  label: string;
  placeholder: string;
  /** Whether it can be a document or a project too. */
  links?: boolean;
  /** Its button, and what that does: "Add", "add it". */
  verb: string;
  doing: string;
  autoFocus: boolean;
  onEscape: () => void;
  send: (to: Match) => Promise<void>;
  /** What stands above the field. */
  children?: ReactNode;
}

/** Focuses the first match, now or, for an Enter that came before the answer, as soon as that is there. */
function useToFirstMatch(form: RefObject<HTMLFormElement | null>, text: string, matches: Matches | null) {
  const list = useRef<HTMLUListElement>(null);
  const waiting = useRef<string | null>(null);
  const toFirst = () => list.current?.querySelector('button')?.focus();
  useEffect(() => {
    if (waiting.current === null || matches === null) return;
    if (waiting.current === text && form.current?.contains(document.activeElement) === true) toFirst();
    waiting.current = null;
  });
  const go = () => {
    if (matches === null) waiting.current = text;
    else toFirst();
  };
  return { list, go };
}

/** The form's state and its one write. */
function useTarget(props: TargetFormProps) {
  const { task, kind } = props;
  const { store } = useStore();
  const { can, paused } = useWrites();
  const enabled = can(props.method);
  const [text, setText] = usePaneText(task, kind, props.about);
  const { busy, error, run } = useWrite(task.id, kind);
  const matches = useMatches(task, kind, props.links === true);
  const field = useFieldFocus(props.autoFocus);
  const form = useRef<HTMLFormElement>(null);
  const { list, go } = useToFirstMatch(form, text, matches);
  const exact = matches?.exact === true ? matches.shown[0] : undefined;

  async function send(to: Match): Promise<void> {
    if (!enabled) return;
    await run(async () => {
      await props.send(to);
      focusBack(form, field);
      store.fields.sent(task.id, kind, text);
    });
  }
  const submit = () => (exact === undefined ? go() : void send(exact));
  return { enabled, placeholder: enabled ? props.placeholder : paused, text, setText, busy, error, matches, exact, field, form, list, send, submit };
}

export function TargetForm(props: TargetFormProps) {
  const { enabled, placeholder, text, setText, busy, error, matches, exact, field, form, list, send, submit } = useTarget(props);
  return (
    <form
      ref={form}
      className="pane-add pane-link-form"
      aria-label={props.name}
      onKeyDown={inlineKeys(props.onEscape)}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      {props.children}
      <PaneInput
        field={field}
        label={props.label}
        placeholder={placeholder}
        value={text}
        enabled={enabled}
        onChange={setText}
        onSend={submit}
      >
        {exact !== undefined && (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined}>
            {props.verb}
          </Button>
        )}
      </PaneInput>
      <NotTaken method={props.method} />
      {matches !== null && matches.shown.length > 0 && (
        <MatchList matches={matches.shown} list={list} enabled={enabled} onPick={(match) => void send(match)} />
      )}
      <p className="pane-hint" role="status">
        {matches === null ? null : matchesSay(matches, props.links === true, props.doing)}
      </p>
      <Refusal error={error} />
    </form>
  );
}
