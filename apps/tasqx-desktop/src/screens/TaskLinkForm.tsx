import { useEffect, useState } from 'react';

import type { LinkAddResult, TaskDetail } from '../api/types';
import type { Match } from '../state/paneFields';
import { useStore } from '../state/store';
import { Field } from '../ui/primitives';
import { KINDS } from './linkKinds';
import type { Kind } from './linkKinds';
import { usePaneText } from './PaneField';
import { useWrites } from './paneWrites';
import { TargetForm } from './TargetForm';

/**
 * Tying the task to something (#114): a dependency either way, or a stored
 * link to any node, read from this task's end (D329).
 */

/** How they relate: fixed when the form opens, and from then on only the reader changes it. */
function useKind(task: TaskDetail): { kind: Kind; kinds: Kind[]; pick: (value: string) => void } {
  const { store } = useStore();
  const { offers } = useWrites();
  const [typed] = usePaneText(task, 'link');
  const [chosen, keep] = usePaneText(task, 'link-kind');
  const offered = KINDS.filter(({ method }) => offers(method));
  const [value, setValue] = useState(() => {
    // With text beside it, it is the choice that text was typed under, whatever this daemon takes.
    const known = KINDS.find((each) => each.value === chosen);
    return (known !== undefined && (typed !== '' || offered.includes(known)) ? known : (offered[0] ?? KINDS[0]!)).value;
  });
  useEffect(() => {
    if (chosen !== value) keep(value);
  });
  const kind = KINDS.find((each) => each.value === value)!;
  const pick = (next: string) => {
    setValue(next);
    store.fields.touch(task.id, 'link');
  };
  return { kind, kinds: offered.includes(kind) ? offered : [kind, ...offered], pick };
}

export interface TaskLinkFormProps {
  task: TaskDetail;
  autoFocus: boolean;
  onEscape: () => void;
  say: (said: string | null) => void;
}

export function TaskLinkForm({ task, autoFocus, onEscape, say }: TaskLinkFormProps) {
  const { store } = useStore();
  const { writable } = useWrites();
  const { kind, kinds, pick } = useKind(task);
  const isLink = kind.method === 'link.add';

  async function send({ node }: Match): Promise<void> {
    say(null);
    if (!isLink) {
      const other = node.replace(/^task:/, '');
      const ends = kind.value === 'blocks' ? { ref: other, depends_on: task.id } : { ref: task.id, depends_on: other };
      await store.task.write(task.id, 'dependency.add', ends);
      return;
    }
    const [end, relation] = kind.value.split(':');
    const self = `task:${task.id}`;
    const ends = end === 'out' ? { from: self, to: node } : { from: node, to: self };
    const link = await store.task.write<LinkAddResult>(task.id, 'link.add', { ...ends, relation });
    if (!link.created) say('That link was there already.');
  }

  return (
    <TargetForm
      task={task}
      kind="link"
      name={`Link #${task.short_id}`}
      method={kind.method}
      links={isLink}
      label={isLink ? 'Task, document or project' : 'Task'}
      placeholder={isLink ? '#12, or words to search for' : '#12, or words from its title'}
      verb="Add"
      doing="add it"
      autoFocus={autoFocus}
      onEscape={onEscape}
      send={send}
    >
      <Field label={`How #${task.short_id} relates`}>
        <select value={kind.value} disabled={!writable} onChange={(event) => pick(event.target.value)}>
          {kinds.map(({ value, says }) => (
            <option key={value} value={value}>
              {says}
            </option>
          ))}
        </select>
      </Field>
    </TargetForm>
  );
}
