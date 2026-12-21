import { useState } from 'react';

import type { TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { evidenceOf } from './checkParts';
import { CheckRow } from './CheckRow';
import { LeftText, typedFor } from './LeftText';
import { useAsk } from './PaneAsk';
import { AddField, usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import { excerpt, tellApart } from './paneNames';
import { ItemButton, PaneSection } from './paneParts';
import { useWrites } from './paneWrites';

/**
 * The task's checks (D138): claims tasqx stores and never runs. Each is marked
 * open, passed or failed, with the evidence for it, or removed (#113).
 */

export function TaskChecks({ task }: { task: TaskDetail }) {
  const { state, store } = useStore();
  const { offers, writable } = useWrites();
  const [typed] = usePaneText(task, 'check');
  const adding = useDisclosure(typed !== '');
  const ask = useAsk(task.id, 'check', (key) => !task.checks.some((check) => check.id === key));
  const [had] = useState(task.checks.length > 0);
  const canAdd = offers('check.add');
  const left = typedFor(
    state.paneText,
    ({ task: { id }, kind }) => id === task.id && kind.startsWith(evidenceOf('')) && !task.checks.some((check) => kind === evidenceOf(check.id)),
  );
  const extras = tellApart(task.checks.map(({ body }, at) => ({ body, detail: `check ${at + 1}` })));
  if (task.checks.length === 0 && !canAdd && !had && !adding.open && left.length === 0) return null;
  const passed = task.checks.filter((check) => check.state === 'passed').length;
  return (
    <PaneSection
      name="checks"
      label="Checks"
      count={task.checks.length === 0 ? undefined : `${passed}/${task.checks.length}`}
      said={ask.said}
      action={
        canAdd && (
          <ItemButton
            icon="plus"
            label="Add a check"
            opens="check"
            buttonRef={adding.opener}
            expanded={adding.open}
            disabled={!writable}
            onClick={adding.toggle}
          />
        )
      }
    >
      {left.map(({ kind, text, about }) => (
        <LeftText
          key={kind}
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
