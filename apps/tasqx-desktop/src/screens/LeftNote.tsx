import type { TaskDetail } from '../api/types';
import type { PaneText } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { LeftText } from './LeftText';
import { EDIT, MOVE } from './noteParts';
import { excerpt } from './paneNames';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** Text typed over, or about, an annotation that is no longer on this task. */
export function LeftNote({ task, left }: { task: TaskDetail; left: PaneText }) {
  const { store } = useStore();
  const { offers, can } = useWrites();
  const { busy, error, run } = useWrite(task.id, `re-add:${left.kind}`);
  const drop = () => store.fields.setText(task.id, left.kind, null);
  const about = excerpt(left.about ?? '');
  if (left.kind.startsWith(MOVE)) {
    return <LeftText said={`This was where to move an annotation that is gone: “${about}”.`} text={left.text} onDiscard={drop} />;
  }
  const removed = task.annotations_removed.some(({ id }) => EDIT + id === left.kind);
  return (
    <>
      <LeftText
        said={`The annotation you were editing was ${removed ? 'removed' : 'moved or removed'} elsewhere.`}
        text={left.text}
        onDiscard={drop}
      >
        {offers('annotation.add') && (
          <Button
            size="sm"
            disabled={!can('annotation.add')}
            aria-busy={busy || undefined}
            onClick={() =>
              void run(async () => {
                await store.task.write(task.id, 'annotation.add', { ref: task.id, body: left.text });
                drop();
              })
            }
          >
            Add as a new annotation
          </Button>
        )}
      </LeftText>
      <Refusal error={error} />
    </>
  );
}
