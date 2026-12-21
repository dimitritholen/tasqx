import { useRef } from 'react';

import { LINK_RELATIONS } from '../api/types';
import type { LinkAddResult, TaskDetail } from '../api/types';
import { relationSays } from '../state/neighbours';
import { useStore } from '../state/store';
import { isReference, taskRef } from '../state/taskRef';
import { Icon } from '../ui/icons';
import { Button, Field } from '../ui/primitives';
import { PaneInput, useFieldFocus, usePaneText } from './PaneField';
import { inlineKeys, NotTaken, Refusal, tellApart, useWrite, useWrites } from './paneWrites';
import { useMatches } from './useMatches';
import type { Matches } from './useMatches';

/**
 * Tying the task to something (#114): a dependency either way, or a stored
 * link to any node, read from this task's end. The other end is named by its
 * id or picked from what matches the words typed (D329).
 */

type Kind = { value: string; says: string; method: 'dependency.add' | 'link.add' };

const DEPENDENCIES: Kind[] = [
  { value: 'blocked-by', says: 'blocked by', method: 'dependency.add' },
  { value: 'blocks', says: 'blocks', method: 'dependency.add' },
];
const LINKS = LINK_RELATIONS.flatMap((relation): Kind[] => [
  { value: `out:${relation}`, says: relationSays(relation, false), method: 'link.add' },
  { value: `in:${relation}`, says: relationSays(relation, true), method: 'link.add' },
]);
const KINDS = [...DEPENDENCIES, ...LINKS];

/** `memory.search` has no prefix match, so half a word finds a task and no document. */
const WHOLE_WORDS = ' Documents are found by whole words.';

/** What the search found, in words: how much of it is shown and what could not be searched. */
function searchSays({ shown, more, failed }: Matches, links: boolean): string {
  const missing = failed.length === 0 ? '' : `${failed.join(' and ')} could not be searched. `;
  const words = links && !failed.includes('Documents') ? WHOLE_WORDS : '';
  if (shown.length === 0) return `${missing || 'Nothing matches. '}An id like #12 always works.${words}`;
  if (more > 0) return `${missing}These are ${shown.length} of ${shown.length + more}; another word narrows it. Pick one to add it.${words}`;
  return `${missing}Pick one to add it.${words}`;
}

export function TaskLinkForm({
  task,
  autoFocus,
  onEscape,
  say,
}: {
  task: TaskDetail;
  autoFocus: boolean;
  onEscape: () => void;
  say: (said: string | null) => void;
}) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, can, paused } = useWrites();
  const { busy, error, run } = useWrite(task.id, 'link');
  const [chosen, setKind] = usePaneText(task, 'link-kind');
  const [text, setText] = usePaneText(task, 'link');
  const offered = KINDS.filter(({ method }) => offers(method));
  // What was chosen stays chosen on a daemon that no longer takes it, and then only reads.
  const kind = KINDS.find(({ value }) => value === chosen) ?? offered[0] ?? KINDS[0]!;
  const kinds = offered.includes(kind) ? offered : [kind, ...offered];
  const enabled = can(kind.method);
  const isLink = kind.method === 'link.add';
  const matches = useMatches(task, text, isLink);
  const extras = tellApart((matches?.shown ?? []).map(({ shortId, title, node }) => ({ body: `${shortId ?? ''} ${title}`, detail: node.slice(-8) })));
  const field = useFieldFocus(autoFocus);
  const list = useRef<HTMLUListElement>(null);

  /** `other` is a number or an id as it was typed, or the `type:<uuid>` of the match picked. */
  async function send(other: number | string): Promise<void> {
    if (!enabled) return;
    say(null);
    await run(async () => {
      if (!isLink) {
        const end = typeof other === 'string' ? other.replace(/^task:/, '') : other;
        const ends = kind.value === 'blocks' ? { ref: end, depends_on: task.id } : { ref: task.id, depends_on: end };
        await store.task.write(task.id, 'dependency.add', ends);
      } else {
        const [end, relation] = kind.value.split(':');
        const self = `task:${task.id}`;
        const ends = end === 'out' ? { from: self, to: other } : { from: other, to: self };
        const link = await store.task.write<LinkAddResult>(task.id, 'link.add', { ...ends, relation });
        if (!link.created) say('That link was there already.');
      }
      store.task.sent(task.id, 'link', text);
      field.current?.focus();
    });
  }

  function submit(): void {
    const typed = text.trim();
    if (isReference(typed)) void send(taskRef(typed));
    // Words name nothing for certain: the reader picks.
    else list.current?.querySelector('button')?.focus();
  }

  return (
    <form
      className="pane-add pane-link-form"
      aria-label={`Link #${id}`}
      onKeyDown={inlineKeys(onEscape)}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <Field label={`How #${id} relates`}>
        <select value={kind.value} disabled={!enabled && offered.length === 0} onChange={(event) => setKind(event.target.value)}>
          {kinds.map(({ value, says }) => (
            <option key={value} value={value}>
              {says}
            </option>
          ))}
        </select>
      </Field>
      <PaneInput
        field={field}
        label={isLink ? 'Task, document or project' : 'Task'}
        placeholder={!enabled ? paused : isLink ? '#12, or words to search for' : '#12, or words from its title'}
        value={text}
        enabled={enabled}
        onChange={setText}
        onSend={submit}
      >
        {isReference(text.trim()) && (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined}>
            Add
          </Button>
        )}
      </PaneInput>
      <NotTaken method={kind.method} />
      {matches !== null && matches.shown.length > 0 && (
        <ul ref={list} className="pane-list" aria-label="Matches">
          {matches.shown.map((match, at) => (
            <li key={match.node} className="pane-link">
              <button
                type="button"
                className="pane-link-open"
                aria-label={extras[at] === '' ? undefined : `${match.title}${extras[at]!}`}
                disabled={!enabled}
                onClick={() => void send(match.node)}
              >
                <Icon name={match.icon} size={14} />
                <span className="pane-link-title">
                  {match.shortId !== null && <span className="mono muted">#{match.shortId}</span>} {match.title}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <p className="pane-hint" role="status">
        {matches === null ? null : searchSays(matches, isLink)}
      </p>
      <Refusal error={error} />
    </form>
  );
}
