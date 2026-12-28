import { restoreFocus, selectedRow, usePane } from '../shell/pane';
import { Button } from '../ui/primitives';
import { excerpt } from './paneNames';
import { setSelection } from './route';
import type { Unseen } from './useNewTaskForm';

const createdLine = ({ task, unknown }: Unseen): string =>
  `Created #${task.short_id} “${excerpt(task.title)}” ${task.project === null ? 'without a project' : `in ${task.project}`}. ${
    unknown === undefined ? 'The current filter hides it.' : `Could not check whether the current filter shows it: ${unknown}`
  }`;

/** Says where a new task went that the list does not show. The region is there before its text, or a screen reader misses it. */
export function NewTaskNews({ unseen, onDismiss }: { unseen: Unseen | null; onDismiss: () => void }) {
  const pane = usePane();
  function dismiss(): void {
    onDismiss();
    restoreFocus(selectedRow(), () => document.getElementById('main-content'));
  }
  return (
    <div role="status" className="new-task-news">
      {unseen !== null && (
        <>
          <p>{createdLine(unseen)}</p>
          <div className="edit-buttons">
            <Button
              size="sm"
              onClick={(event) => {
                setSelection(unseen.task.short_id);
                pane.open(event.currentTarget);
              }}
            >
              Open #{unseen.task.short_id}
            </Button>
            <Button size="sm" variant="ghost" onClick={dismiss}>
              Dismiss
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
