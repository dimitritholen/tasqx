import type { TaskDetail } from '../api/types';
import type { PaneText } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { LeftText } from './LeftText';
import { EDIT } from './NoteEditor';
import { MOVE } from './NoteRow';
import { excerpt } from './paneNames';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** Text typed over, or about, an annotation that is no longer on this task. */
export function LeftNote({ task, left, name }: { task: TaskDetail; left: PaneText; name: string }) {
  const { store } = useStore();
  const { offers, can } = useWrites();
  const { busy, error, run } = useWrite(task.id, left.kind);
  const drop = () => store.fields.setText(task.id, left.kind, null);
  const about = excerpt(left.about ?? '');
  if (left.kind.startsWith(MOVE)) {
    return <LeftText name={name} said={`This was where to move an annotation that is gone: “${about}”.`} text={left.text} onDiscard={drop} />;
  }
  const removed = task.annotations_removed.some(({ id }) => EDIT + id === left.kind);
  return (
    <>
      <LeftText
        name={name}
        said={`The annotation you were editing was ${removed ? 'removed' : 'moved or removed'} elsewhere.`}
        text={left.text}
        onDiscard={drop}
      >
        {offers('annotation.add') && (
          <Button
            size="sm"
            disabled={!can('annotation.add')}
            aria-busy={busy || undefined}
            aria-label={`Add as a new annotation: ${name}`}
            onClick={() => void run(async () => void (await store.task.write(task.id, 'annotation.add', { ref: task.id, body: left.text })))}
          >
            Add as a new annotation
          </Button>
        )}
      </LeftText>
      <Refusal error={error} />
    </>
  );
}
