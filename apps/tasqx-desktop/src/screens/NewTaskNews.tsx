import { useState } from 'react';

import { restoreFocus, selectedRow } from '../shell/pane';
import { Button } from '../ui/primitives';
import { useOpenTask } from './ActivityRow';
import { excerpt } from './paneNames';
import type { Unseen } from './useNewTaskForm';

const createdLine = ({ task, unknown }: Unseen): string =>
  `Created #${task.short_id} “${excerpt(task.title)}” ${task.project === null ? 'without a project' : `in ${task.project}`}. ${
    unknown === undefined ? 'The current filter hides it.' : `Could not check whether the current filter shows it: ${unknown}`
  }`;

function News({ unseen, onDismiss }: { unseen: Unseen; onDismiss: () => void }) {
  const { id, short_id: shortId } = unseen.task;
  const [gone, setGone] = useState(false);
  const { said, open } = useOpenTask(() => setGone(true));
  function dismiss(): void {
    onDismiss();
    restoreFocus(selectedRow(), () => document.getElementById('main-content'));
  }
  return (
    <>
      <p>{gone ? said : createdLine(unseen)}</p>
      {!gone && said !== '' && <p>{said}</p>}
      <div className="edit-buttons">
        {!gone && (
          <Button size="sm" onClick={(event) => void open({ id, shortId }, event.currentTarget)}>
            Open #{shortId}
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={dismiss}>
          Dismiss
        </Button>
      </div>
    </>
  );
}

/** Says where a new task went that the list does not show. The region is there before its text, or a screen reader misses it. */
export function NewTaskNews({ unseen, onDismiss }: { unseen: Unseen | null; onDismiss: () => void }) {
  return (
    <div role="status" className="new-task-news" data-row tabIndex={-1}>
      {unseen !== null && <News key={unseen.task.id} unseen={unseen} onDismiss={onDismiss} />}
    </div>
  );
}
