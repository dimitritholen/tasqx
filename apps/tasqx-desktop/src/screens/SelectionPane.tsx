import { CANCEL, DONE } from '../state/bulkChange';
import { useStore } from '../state/store';
import { Action } from './PaneAction';
import { useWrites } from './paneWrites';
import { SelectionAsk } from './SelectionAsk';
import { SelectionForm } from './SelectionForm';
import { useSeveral } from './selecting';

/** The pane while several tasks are selected (D397): how many, and what can be done with all of them. */

const TOO_OLD = 'The tasqx daemon is older than this app and cannot change several tasks at once. Update tasqx and restart its daemon.';

export function SelectionPane() {
  const { several } = useStore().store.task;
  const now = useSeveral();
  const { writable, offers } = useWrites();
  const offered = offers('task.bulk', 'dry_run');
  const title = now.at === 'reading' ? 'Selecting all…' : `${now.rows.length} tasks selected`;
  return (
    <>
      <div className="pane-bar" aria-hidden="true">
        <span className="pane-bar-title">{title}</span>
      </div>
      <header className="pane-h">
        <h2 data-focus="title" tabIndex={-1}>
          {title}
        </h2>
        {offered && now.at === 'several' && (
          <div className="pane-actions" data-focus-group="selection">
            <Action label="Done" icon="check" letter="d" primary onPress={() => several.ask(DONE)} />
            <Action label="Cancel tasks" icon="close" onPress={() => several.ask(CANCEL)} />
          </div>
        )}
        {!writable && <p className="pane-paused">Paused while offline · reading still works</p>}
      </header>
      <div className="pane-b">
        {!offered && <p className="pane-hint pane-selection-hint">{TOO_OLD}</p>}
        {offered && now.at === 'several' && <SelectionForm rows={now.rows} onAsk={(changes) => several.ask(changes)} />}
        {now.at === 'asking' && (
          <div className="pane-cancel" data-focus-group="selection">
            <SelectionAsk key={JSON.stringify(now.changes)} asking={now.changes} />
          </div>
        )}
      </div>
    </>
  );
}
