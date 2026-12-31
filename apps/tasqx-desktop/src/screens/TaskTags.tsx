import type { TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import { AddButton } from './paneParts';
import { useWrites } from './paneWrites';

/** The task's tags, added and removed one at a time (`tag.add`, `tag.remove`; #107). */

/** `+a b` → `a`, `b`: a tag has no space in it, and the plus is how one is written. */
export function splitTags(text: string): string[] {
  return text
    .split(/\s+/)
    .map((tag) => tag.replace(/^\+/, ''))
    .filter((tag) => tag !== '');
}

interface TagProps {
  tag: string;
  ask: Ask;
}

function Tag({ tag, ask }: TagProps) {
  const { offers, writable } = useWrites();
  return (
    <span className="tag" data-item>
      <span className="tag-name">+{tag}</span>
      {offers('tag.remove') && (
        <button
          type="button"
          className="tag-remove"
          aria-label={`Remove tag +${tag}`}
          title={`Remove +${tag}`}
          disabled={!writable}
          onClick={(event) => ask.ask(tag, `+${tag}`, event)}
        >
          <Icon name="close" size={10} />
        </button>
      )}
    </span>
  );
}

export function TaskTags({ task }: { task: TaskDetail }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers } = useWrites();
  const [typed] = usePaneText(task, 'tag');
  const adding = useDisclosure(typed !== '');
  const ask = useAsk(task.id, 'tag', (tag) => !task.tags.includes(tag));
  return (
    <div data-focus-group="tags">
      <span className="pane-tags">
        {task.tags.map((tag) => (
          <Tag key={tag} tag={tag} ask={ask} />
        ))}
        {offers('tag.add') && <AddButton label="Add a tag" opens="tag" adding={adding} />}
      </span>
      {ask.key !== null && (
        <PaneAsk
          key={ask.key}
          ask={ask}
          label={`Remove tag +${ask.key}`}
          method="tag.remove"
          verb="Remove tag"
          done={`Removed +${ask.key}.`}
          send={async (still) => void (await store.task.write(task.id, 'tag.remove', { ref: task.id, tags: [ask.key] }, { still }))}
        >
          <p>
            Remove <span className="mono">+{ask.key}</span> from #{id}?
          </p>
        </PaneAsk>
      )}
      {adding.open && (
        <AddField
          task={task}
          kind="tag"
          method="tag.add"
          label="New tag"
          placeholder="+tag"
          autoFocus={adding.byHand}
          onEscape={adding.close}
          send={async (text) => {
            const tags = splitTags(text);
            if (tags.length > 0) await store.task.write(task.id, 'tag.add', { ref: task.id, tags });
          }}
        />
      )}
      <p className="pane-said" role="status">
        {ask.said}
      </p>
    </div>
  );
}
