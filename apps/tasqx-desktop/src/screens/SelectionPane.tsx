import { useStore } from '../state/store';
import { Action } from './PaneAction';
import { useWrites } from './paneWrites';
import { SelectionAsk } from './SelectionAsk';
import { useSeveral } from './selecting';

/** The pane while several tasks are selected (D397): how many, and what can be done with all of them. */

const TOO_OLD = 'The tasqx daemon is older than this app and cannot change several tasks at once. Update tasqx and restart its daemon.';

export function SelectionPane() {
  const { several } = useStore().store.task;
  const now = useSeveral();
  const { writable, offers } = useWrites();
  const offered = offers('task.bulk', 'dry_run');
  return (
    <>
      <header className="pane-h">
        <h2 data-focus="title" tabIndex={-1}>
          {now.at === 'reading' ? 'Selecting all…' : `${now.rows.length} tasks selected`}
        </h2>
        {offered && now.at === 'several' && (
          <div className="pane-actions" data-focus-group="selection">
            <Action label="Done" icon="check" letter="d" primary onPress={() => several.ask('task.done')} />
            <Action label="Cancel tasks" icon="close" onPress={() => several.ask('task.cancel')} />
          </div>
        )}
        {!writable && <p className="pane-paused">Paused while offline · reading still works</p>}
      </header>
      <div className="pane-b">
        {!offered && <p className="pane-hint pane-selection-hint">{TOO_OLD}</p>}
        {now.at === 'asking' && (
          <div className="pane-cancel" data-focus-group="selection">
            <SelectionAsk key={now.method} method={now.method} />
          </div>
        )}
      </div>
    </>
  );
}
