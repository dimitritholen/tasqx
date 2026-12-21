import type { TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { PaneAsk, useAsk } from './PaneAsk';
import { AddField, ItemButton, useDisclosure, usePaneText, useWrites } from './paneWrites';

/** The task's tags, added and removed one at a time (`tag.add`, `tag.remove`; #107). */

/** `+a b` → `a`, `b`: a tag has no space in it, and the plus is how one is written. */
export function splitTags(text: string): string[] {
  return text
    .split(/\s+/)
    .map((tag) => tag.replace(/^\+/, ''))
    .filter((tag) => tag !== '');
}

export function TaskTags({ task }: { task: TaskDetail }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const [typed] = usePaneText(`${id}:tag`);
  const adding = useDisclosure(typed !== '');
  const ask = useAsk((tag) => task.tags.includes(tag));
  return (
    <div data-focus-group="tags">
      <span className="pane-tags">
        {task.tags.map((tag) => (
          <span className="tag" key={tag} data-item>
            +{tag}
            {offers('tag.remove') && (
              <button
                type="button"
                className="tag-remove"
                aria-label={`Remove tag +${tag}`}
                title={`Remove +${tag}`}
                disabled={!writable}
                onClick={() => ask.ask(tag, `+${tag}`)}
              >
                <Icon name="close" size={10} />
              </button>
            )}
          </span>
        ))}
        {offers('tag.add') && (
          <ItemButton
            icon="plus"
            label="Add a tag"
            opens="tag"
            buttonRef={adding.opener}
            expanded={adding.open}
            disabled={!writable}
            onClick={adding.toggle}
          />
        )}
      </span>
      {ask.key !== null && (
        <PaneAsk
          key={ask.key}
          ask={ask}
          label={`Remove tag +${ask.key}`}
          verb="Remove tag"
          done={`Removed +${ask.key}.`}
          send={async () => void (await store.taskAction(id, 'tag.remove', { tags: [ask.key] }))}
        >
          <p>
            Remove <span className="mono">+{ask.key}</span> from #{id}?
          </p>
        </PaneAsk>
      )}
      {adding.open && (
        <AddField
          task={id}
          kind="tag"
          label="New tag"
          placeholder="+tag"
          autoFocus={adding.byHand}
          onEscape={adding.close}
          send={async (text) => {
            const tags = splitTags(text);
            if (tags.length > 0) await store.taskAction(id, 'tag.add', { tags });
          }}
        />
      )}
      <p className="pane-said" role="status">
        {ask.said}
      </p>
    </div>
  );
}
