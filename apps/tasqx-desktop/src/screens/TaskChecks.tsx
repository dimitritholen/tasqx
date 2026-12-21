import type { TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { CheckRow } from './CheckRow';
import { leftName, LeftText, typedFor } from './LeftText';
import { evidenceOf } from './MarkForm';
import { useAsk } from './PaneAsk';
import { AddField, usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import { apart, excerpt, tellApart } from './paneNames';
import { AddButton, PaneSection } from './paneParts';
import { useWrites } from './paneWrites';

/**
 * The task's checks (D138): claims tasqx stores and never runs. Each is marked
 * open, passed or failed, with the evidence for it, or removed (#113).
 */

export function TaskChecks({ task }: { task: TaskDetail }) {
  const { state, store } = useStore();
  const { offers } = useWrites();
  const [typed] = usePaneText(task, 'check');
  const adding = useDisclosure(typed !== '');
  const ask = useAsk(task.id, 'check', (key) => !task.checks.some((check) => check.id === key));
  const canAdd = offers('check.add');
  const left = typedFor(
    state.paneText,
    ({ task: { id }, kind }) => id === task.id && kind.startsWith(evidenceOf('')) && !task.checks.some((check) => kind === evidenceOf(check.id)),
  );
  const leftNames = apart(left.map((each) => ({ name: leftName(each), id: each.kind.slice(-8) })));
  const extras = tellApart(task.checks.map(({ id, body }) => ({ id, body })));
  if (task.checks.length === 0 && !canAdd && !adding.open && left.length === 0 && ask.key === null && ask.said === null) return null;
  const passed = task.checks.filter((check) => check.state === 'passed').length;
  return (
    <PaneSection
      name="checks"
      label="Checks"
      count={task.checks.length === 0 ? undefined : `${passed}/${task.checks.length}`}
      said={ask.said}
      action={canAdd && <AddButton label="Add a check" opens="check" adding={adding} />}
    >
      {left.map(({ kind, text, about }, at) => (
        <LeftText
          key={kind}
          name={leftNames[at]!}
          said={`This was evidence for a check that is gone: “${excerpt(about ?? '')}”.`}
          text={text}
          onDiscard={() => store.fields.setText(task.id, kind, null)}
        />
      ))}
      {task.checks.length > 0 && (
        <ul className="pane-list">
          {task.checks.map((check, at) => (
            <CheckRow key={check.id} task={task} check={check} extra={extras[at]!} ask={ask} />
          ))}
        </ul>
      )}
      {adding.open && (
        <AddField
          task={task}
          kind="check"
          method="check.add"
          label="New check"
          placeholder="What done means"
          autoFocus={adding.byHand}
          onEscape={adding.close}
          send={async (body) => void (await store.task.write(task.id, 'check.add', { ref: task.id, body }))}
        />
      )}
    </PaneSection>
  );
}
