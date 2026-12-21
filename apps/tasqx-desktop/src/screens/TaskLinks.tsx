import type { TaskDetail } from '../api/types';
import { neighbours } from '../state/neighbours';
import { Button } from '../ui/primitives';
import { LinkRow } from './LinkRow';
import { useAsk } from './PaneAsk';
import { usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import { tellApart } from './paneNames';
import { ItemButton, PaneSection, Refusal } from './paneParts';
import { useWrites } from './paneWrites';
import { TaskLinkForm } from './TaskLinkForm';
import { useTaskGraph } from './useTaskGraph';

/** What the task is tied to: blockers both ways, and its stored links (D329). */

export function TaskLinks({ task }: { task: TaskDetail }) {
  const { offers, writable } = useWrites();
  const { graph, error, retry } = useTaskGraph(task);
  const [typed] = usePaneText(task, 'link');
  const adding = useDisclosure(typed !== '');
  const rows = neighbours(task, graph);
  // A graph that was cut short does not say that a link it leaves out is gone.
  const ask = useAsk(task.id, 'link', (key) => !rows.some((row) => row.key === key) && !(graph?.truncated === true && key.startsWith('link:')));
  const extras = tellApart(rows.map(({ says, title, shortId, key }) => ({ body: `${says} ${shortId ?? ''} ${title ?? ''}`, detail: key.slice(-8) })));
  const canAdd = offers('dependency.add') || offers('link.add');
  if (rows.length === 0 && error === null && !canAdd && ask.said === null && !adding.open) return null;
  return (
    <PaneSection
      name="linked"
      label="Linked"
      count={rows.length === 0 ? undefined : rows.length}
      said={ask.said}
      action={
        canAdd && (
          <ItemButton
            icon="plus"
            label="Add a blocker or link"
            opens="link"
            buttonRef={adding.opener}
            expanded={adding.open}
            disabled={!writable}
            onClick={adding.toggle}
          />
        )
      }
    >
      {rows.length > 0 && (
        <ul className="pane-list">
          {rows.map((row, at) => (
            <LinkRow key={row.key} task={task} row={row} extra={extras[at]!} graph={graph} ask={ask} />
          ))}
        </ul>
      )}
      {graph?.truncated === true && <p className="pane-hint">There are more than the {rows.length} shown here; the Graph screen has the rest.</p>}
      {error !== null && (
        <Refusal error={error}>
          <p>Titles and links could not be read.</p>
          <div className="edit-buttons">
            <Button size="sm" disabled={!writable} onClick={retry}>
              Retry
            </Button>
          </div>
        </Refusal>
      )}
      {adding.open && <TaskLinkForm task={task} autoFocus={adding.byHand} onEscape={adding.close} say={ask.say} />}
    </PaneSection>
  );
}
