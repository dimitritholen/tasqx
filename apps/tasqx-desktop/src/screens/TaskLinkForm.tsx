import { useRef } from 'react';

import type { LinkAddResult, TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { isReference, taskRef } from '../state/taskRef';
import { Icon } from '../ui/icons';
import { Button, Field } from '../ui/primitives';
import { KINDS } from './linkKinds';
import { searchSays } from './LinkMatches';
import { PaneInput, usePaneText } from './PaneField';
import { inlineKeys, useFieldFocus } from './paneFocus';
import { tellApart } from './paneNames';
import { NotTaken, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { useMatches } from './useMatches';

/**
 * Tying the task to something (#114): a dependency either way, or a stored
 * link to any node, read from this task's end. The other end is named by its
 * id or picked from what matches the words typed (D329).
 */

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
      store.fields.sent(task.id, 'link', text);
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
