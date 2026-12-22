import { useEffect, useRef } from 'react';
import type { ReactNode, RefObject } from 'react';

import type { TaskDetail } from '../api/types';
import type { Match } from '../state/paneFields';
import { Icon } from '../ui/icons';
import { Button } from '../ui/primitives';
import type { Matches } from './findMatches';
import { FieldNotice } from './FieldNotice';
import type { Reading } from './FieldNotice';
import { nodeIcon } from './linkKinds';
import { PaneInput, usePaneText } from './PaneField';
import { focusBack, inlineKeys, useFieldFocus } from './paneFocus';
import { tellApart } from './paneNames';
import { NotTaken } from './paneParts';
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
  /** Where it decides on what was read: nothing is sent while that has changed. */
  reading?: Reading;
  onEscape: () => void;
  send: (to: Match) => Promise<void>;
  /** What stands above the field. */
  children?: ReactNode;
}

/** `memory.search` has no prefix match, so half a word finds a task and no document. */
const WHOLE_WORDS = ' Documents are found by whole words.';

/** What was found, in words. `doing` is what picking does: "add it". */
function matchesSay({ shown, more, failed, exact, error }: Matches, links: boolean, doing: string): string {
  if (error !== null) return error.message;
  if (exact) return `Press Enter to ${doing}.`;
  const missing = failed.length === 0 ? '' : `${failed.join(' and ')} could not be searched. `;
  const words = links && !failed.includes('Documents') ? WHOLE_WORDS : '';
  if (shown.length === 0) return `${missing || 'Nothing matches. '}An id like #12 always works.${words}`;
  if (more > 0) return `${missing}These are ${shown.length} of ${shown.length + more}; another word narrows it. Pick one to ${doing}.${words}`;
  return `${missing}Pick one to ${doing}.${words}`;
}

interface MatchListProps {
  matches: Match[];
  list: RefObject<HTMLUListElement | null>;
  enabled: boolean;
  /** Picking does nothing for now; what has the focus keeps it. */
  held: boolean;
  onPick: (match: Match) => void;
}

/** What the text can mean, each by its title: pressing one is the yes to it. */
function MatchList({ matches, list, enabled, held, onPick }: MatchListProps) {
  const extras = tellApart(matches.map(({ shortId, title, node }) => ({ body: `${shortId ?? ''} ${title}`, id: node })));
  return (
    <ul ref={list} className="pane-list" aria-label="Matches">
      {matches.map((match, at) => (
        <li key={match.node} className="pane-link">
          <button
            type="button"
            className="pane-link-open"
            aria-label={extras[at] === '' ? undefined : `${match.title}${extras[at]!}`}
            disabled={!enabled}
            aria-disabled={held || undefined}
            // The Enter that brought the focus here, still held down, is not the yes to it.
            onKeyDown={(event) => event.repeat && event.key === 'Enter' && event.preventDefault()}
            onClick={() => onPick(match)}
          >
            <Icon name={nodeIcon(match.type)} size={14} />
            <span className="pane-link-title">
              {match.shortId !== null && <span className="mono muted">#{match.shortId}</span>} {match.title}
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** Focuses the first match, now or, for an Enter that came before the answer, as soon as that is there. */
function useToFirstMatch(form: RefObject<HTMLFormElement | null>, matches: Matches | null) {
  const list = useRef<HTMLUListElement>(null);
  const waiting = useRef(false);
  const toFirst = () => list.current?.querySelector('button')?.focus();
  useEffect(() => {
    if (!waiting.current || matches === null) return;
    waiting.current = false;
    if (form.current?.contains(document.activeElement) === true) toFirst();
  });
  const go = () => {
    if (matches === null) waiting.current = true;
    else toFirst();
  };
  const typed = () => {
    waiting.current = false;
  };
  return { list, go, typed };
}

/** The form's state and its one write. */
function useTarget(props: TargetFormProps) {
  const { task, kind } = props;
  const held = props.reading?.changed === true;
  const { can, paused } = useWrites();
  const enabled = can(props.method);
  const [text, setText] = usePaneText(task, kind, props.about, props.reading?.rev);
  const { busy, error, run } = useWrite(task.id, kind);
  const matches = useMatches(task, kind, props.links === true);
  const field = useFieldFocus(props.autoFocus);
  const form = useRef<HTMLFormElement>(null);
  const { list, go, typed } = useToFirstMatch(form, matches);
  const exact = matches?.exact === true ? matches.shown[0] : undefined;

  async function send(to: Match): Promise<void> {
    if (!enabled || held) return;
    // Sent, the match that was pressed goes with the text; refused, the field is where another is named.
    const sent = await run(async () => {
      await props.send(to);
      focusBack(form, field);
    });
    if (!sent) focusBack(form, field);
  }
  const type = (value: string) => {
    typed();
    setText(value);
  };
  const submit = () => (exact === undefined ? go() : void send(exact));
  return { enabled, held, placeholder: enabled ? props.placeholder : paused, text, type, busy, error, matches, exact, field, form, list, send, submit };
}

export function TargetForm(props: TargetFormProps) {
  const { enabled, held, placeholder, text, type, busy, error, matches, exact, field, form, list, send, submit } = useTarget(props);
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
        onChange={type}
        onSend={submit}
      >
        {exact !== undefined && !held && (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined}>
            {props.verb}
          </Button>
        )}
      </PaneInput>
      <FieldNotice field={field} error={error} reading={props.reading} />
      <NotTaken method={props.method} />
      {matches !== null && matches.shown.length > 0 && (
        <MatchList matches={matches.shown} list={list} enabled={enabled} held={held} onPick={(match) => void send(match)} />
      )}
      <p className="pane-hint" role="status">
        {matches === null || held ? null : matchesSay(matches, props.links === true, props.doing)}
      </p>
    </form>
  );
}
