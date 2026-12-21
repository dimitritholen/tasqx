import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { LINK_RELATIONS } from '../api/types';
import type { LinkAddResult, MemorySearchResult, TaskDetail, TaskListResult } from '../api/types';
import { relationSays } from '../state/neighbours';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, Field } from '../ui/primitives';
import { isChord, Refusal, usePaneText, useWrite, useWrites } from './paneWrites';

/**
 * Tying the task to something (#114): a dependency either way, or a stored
 * link to any node, read from this task's end. The other end is named by its
 * id or picked from what matches the words typed (D329).
 */

type Kind = { value: string; says: string };

const DEPENDENCIES: Kind[] = [
  { value: 'blocked-by', says: 'blocked by' },
  { value: 'blocks', says: 'blocks' },
];
const LINKS: Kind[] = LINK_RELATIONS.flatMap((relation) => [
  { value: `out:${relation}`, says: relationSays(relation, false) },
  { value: `in:${relation}`, says: relationSays(relation, true) },
]);

/** `#12` or `12` is a short id; anything else goes to the daemon as written. */
export function taskRef(text: string): number | string {
  const bare = text.replace(/^#/, '');
  return /^\d+$/.test(bare) ? Number(bare) : bare;
}

const REFERENCE = /^(#?\d+|(task|memory|annotation|project):.+|[0-9a-f]{8}-[0-9a-f-]{27})$/i;

type Match = { ref: number | string; title: string; icon: IconName };

/** `memory.search` has no prefix match, so half a word finds a task and no document. */
const WHOLE_WORDS = ' Documents are found by whole words.';

const SEARCH_AFTER_MS = 150;
const MATCHES = 5;

async function search(client: ApiClient, words: string, links: boolean): Promise<Match[]> {
  // Each word quoted, so that none of them reads as a filter term.
  const filter = words
    .replaceAll('"', ' ')
    .split(/\s+/)
    .filter((word) => word !== '')
    .map((word) => `"${word}"`)
    .join(' ');
  if (filter === '') return [];
  const [tasks, docs] = await Promise.all([
    client.request<TaskListResult>('task.list', { filter, limit: MATCHES + 1 }),
    links && client.supports('memory.search')
      ? client.request<MemorySearchResult>('memory.search', { query: words, scope: 'docs', limit: MATCHES })
      : null,
  ]);
  return [
    ...tasks.tasks.map((row): Match => ({ ref: row.short_id, title: row.title, icon: 'tasks' })),
    ...(docs?.hits ?? []).map((hit): Match => ({ ref: `memory:${hit.id}`, title: hit.title, icon: 'memory' })),
  ];
}

/** What matches the words typed; null while it is not known, or when an id was typed instead. */
function useMatches(task: TaskDetail, text: string, links: boolean): { matches: Match[] | null; failed: boolean } {
  const { client, state: connection } = useConnection();
  const { state } = useStore();
  const [found, setFound] = useState<{ asked: string; matches: Match[]; failed: boolean } | null>(null);
  const live = connection.status === 'live';
  const words = text.trim();
  const asked = `${links ? 'links' : 'tasks'} ${words}`;
  const wanted = live && words.length > 1 && !REFERENCE.test(words);
  useEffect(() => {
    if (!wanted) return;
    let current = true;
    const timer = setTimeout(() => {
      search(client, words, links).then(
        (matches) => current && setFound({ asked, matches, failed: false }),
        () => current && setFound({ asked, matches: [], failed: true }),
      );
    }, SEARCH_AFTER_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [asked, client, links, wanted, words]);
  if (!wanted || found?.asked !== asked) return { matches: null, failed: false };
  const projects = links
    ? state.projects.data
        .filter(({ name }) => name.toLowerCase().includes(words.toLowerCase()))
        .slice(0, MATCHES)
        .map(({ name }): Match => ({ ref: `project:${name}`, title: name, icon: 'projects' }))
    : [];
  return { matches: [...found.matches.filter(({ ref }) => ref !== task.short_id), ...projects], failed: found.failed };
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
  const { offers, writable } = useWrites();
  const { busy, error, run } = useWrite();
  const kinds = [...(offers('dependency.add') ? DEPENDENCIES : []), ...(offers('link.add') ? LINKS : [])];
  const [chosen, setKind] = usePaneText(`${id}:link-kind`);
  const [text, setText] = usePaneText(`${id}:link`);
  const kind = kinds.find(({ value }) => value === chosen) ?? kinds[0]!;
  const isLink = kind.value.includes(':');
  const { matches, failed } = useMatches(task, text, isLink);
  const field = useRef<HTMLTextAreaElement>(null);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    if (autoFocus) field.current?.focus();
  }, [autoFocus]);

  async function send(other: number | string): Promise<void> {
    if (!writable) return;
    say(null);
    const sent = await run(async () => {
      if (kind.value === 'blocked-by') await store.taskAction(id, 'dependency.add', { depends_on: other });
      else if (kind.value === 'blocks') await store.taskAction(id, 'dependency.add', { ref: other, depends_on: id });
      else {
        const [end, relation] = kind.value.split(':');
        const ends = end === 'out' ? { from: id, to: other } : { from: other, to: id };
        const link = await store.linkAction<LinkAddResult>(id, 'link.add', { ...ends, relation });
        if (!link.created) say('That link was there already.');
      }
    });
    if (!sent) return;
    // Typed on while the write was out: that is the next one, so it stays.
    if (store.getState().paneText[`${id}:link`]?.text === text) setText(null);
    field.current?.focus();
  }

  function onKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onEscape();
    } else if (event.key !== 'Tab' && !isChord(event)) {
      // On a match, `d` would complete the task being linked.
      event.stopPropagation();
    }
  }

  function submit(): void {
    const typed = text.trim();
    if (REFERENCE.test(typed)) void send(taskRef(typed));
    // Words name nothing for certain: the reader picks.
    else list.current?.querySelector('button')?.focus();
  }

  return (
    <form
      className="pane-add pane-link-form"
      aria-label={`Link #${id}`}
      onKeyDown={onKeyDown}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <Field label={`How #${id} relates`}>
        <select value={kind.value} disabled={!writable} onChange={(event) => setKind(event.target.value)}>
          {kinds.map(({ value, says }) => (
            <option key={value} value={value}>
              {says}
            </option>
          ))}
        </select>
      </Field>
      <div className="pane-field" data-off={writable ? undefined : 'true'}>
        <textarea
          ref={field}
          rows={1}
          aria-label={isLink ? 'Task, document or project' : 'Task'}
          placeholder={!writable ? 'Paused while offline' : isLink ? '#12, or words to search for' : '#12, or words from its title'}
          value={text}
          readOnly={!writable}
          onChange={(event) => setText(event.target.value === '' ? null : event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing) return;
            event.preventDefault();
            submit();
          }}
        />
        {REFERENCE.test(text.trim()) && (
          <Button size="sm" type="submit" disabled={!writable} aria-busy={busy || undefined}>
            Add
          </Button>
        )}
      </div>
      {matches !== null && matches.length > 0 && (
        <ul ref={list} className="pane-list" aria-label="Matches">
          {matches.map((match) => (
            <li key={match.ref} className="pane-link">
              <button type="button" className="pane-link-open" title={match.title} onClick={() => void send(match.ref)}>
                <Icon name={match.icon} size={14} />
                <span className="pane-link-title">
                  {typeof match.ref === 'number' && <span className="mono muted">#{match.ref}</span>} {match.title}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <p className="pane-hint" role="status">
        {failed
          ? 'The search did not answer. An id like #12 still works.'
          : matches === null
            ? null
            : matches.length === 0
              ? `Nothing matches.${isLink ? WHOLE_WORDS : ''} An id like #12 always works.`
              : `Pick one to add it.${isLink ? WHOLE_WORDS : ''}`}
      </p>
      <Refusal error={error} />
    </form>
  );
}
