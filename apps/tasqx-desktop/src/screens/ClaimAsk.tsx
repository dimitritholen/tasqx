import { useState } from 'react';

import { restoreFocus } from '../shell/pane';
import { ClaimedError } from '../state/guard';
import { ACTIONS } from '../state/openTask';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { useKeepFocus } from './PaneAsk';
import { inlineKeys } from './paneFocus';
import { useWrite, useWrites } from './paneWrites';

/** Whether to go ahead on a task that somebody else has claimed (D376), in the pane or, where no pane shows the task, over the screen. */

const ASKS: Record<string, { ask: string; verb: string }> = {
  'task.done': { ask: 'Mark it done anyway?', verb: 'Mark it done' },
  'task.start': { ask: 'Start it anyway? That ends their claim.', verb: 'Start it' },
  'task.stop': { ask: 'Stop it anyway?', verb: 'Stop it' },
};

export function ClaimAsk({ error, name = 'this task' }: { error: ClaimedError; name?: string }) {
  const { store } = useStore();
  const { can } = useWrites();
  // What was pressed, or the row the key was pressed on.
  const [opener] = useState(() => document.activeElement);
  const keep = useKeepFocus(false);
  const { row, method } = error;
  const { ask, verb } = ASKS[method] ?? { ask: 'Go ahead anyway?', verb: 'Go ahead' };
  const who = `${row.claimed_by} is working on ${name}`;
  const leave = () => {
    store.fields.settle(row.id, ACTIONS);
    restoreFocus(opener);
  };
  const goAhead = () => {
    void store.task.goAhead(error);
    restoreFocus(opener);
  };
  return (
    <div className="pane-ask" role="group" aria-label={who} onKeyDown={inlineKeys(leave)}>
      <p>
        {who}. {ask}
      </p>
      <div className="edit-buttons">
        <button ref={keep} type="button" className="btn btn-secondary btn-sm" onClick={leave}>
          Leave it
        </button>
        <Button size="sm" variant="danger" disabled={!can(method, 'force_claim')} onClick={goAhead}>
          {verb}
        </Button>
      </div>
    </div>
  );
}

/** The question in the pane of the task it is about. */
export function PaneClaimAsk({ task }: { task: string }) {
  const { error } = useWrite(task, ACTIONS);
  return error instanceof ClaimedError ? <ClaimAsk key={error.row.claimed_by} error={error} /> : null;
}
