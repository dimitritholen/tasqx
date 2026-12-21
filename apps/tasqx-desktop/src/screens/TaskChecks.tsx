import type { Check, TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { AddField, ItemButton, PaneSection, Refusal, useDisclosure, usePaneText, useWrite, useWrites } from './paneWrites';

/** The task's checks (D138): claims tasqx stores and never runs. */

/** The mark of a check. As a button it toggles: open or failed → passed, passed → open. */
function CheckMark({ check, onToggle, disabled }: { check: Check; onToggle?: () => void; disabled: boolean }) {
  const glyph = check.state === 'passed' ? <Icon name="check" size={12} /> : check.state === 'failed' ? '!' : null;
  if (onToggle === undefined) {
    return (
      <span className="check-box" data-state={check.state} role="img" aria-label={check.state}>
        {glyph}
      </span>
    );
  }
  return (
    <button
      type="button"
      className="check-box"
      data-state={check.state}
      aria-label={`${check.state === 'passed' ? 'Reopen check' : 'Mark passed'}: ${check.body}`}
      disabled={disabled}
      onClick={onToggle}
    >
      {glyph}
    </button>
  );
}

function CheckRow({ task, check }: { task: number; check: Check }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { error, run } = useWrite();
  const toggle = () =>
    void run(async () => {
      await store.taskAction(task, 'check.set', { check_id: check.id, state: check.state === 'passed' ? 'open' : 'passed' });
    });
  return (
    <li className="pane-check" data-item data-state={check.state}>
      <CheckMark check={check} disabled={!writable} onToggle={offers('check.set') ? toggle : undefined} />
      <div className="pane-check-text">
        <p className="pane-check-body">{check.body}</p>
        {check.state === 'failed' && <p className="pane-check-failed">failed</p>}
        {check.evidence !== null && <p className="pane-evidence">{check.evidence}</p>}
        <Refusal error={error} />
      </div>
    </li>
  );
}

export function TaskChecks({ task }: { task: TaskDetail }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const [typed] = usePaneText(`${id}:check`);
  const adding = useDisclosure(typed !== '');
  const canAdd = offers('check.add');
  if (task.checks.length === 0 && !canAdd) return null;
  const passed = task.checks.filter((check) => check.state === 'passed').length;
  return (
    <PaneSection
      name="checks"
      label="Checks"
      count={task.checks.length === 0 ? undefined : `${passed}/${task.checks.length}`}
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
      {task.checks.length > 0 && (
        <ul className="pane-list">
          {task.checks.map((check) => (
            <CheckRow key={check.id} task={id} check={check} />
          ))}
        </ul>
      )}
      {adding.open && (
        <AddField
          task={id}
          kind="check"
          label="New check"
          placeholder="What done means"
          autoFocus={adding.byHand}
          onEscape={adding.close}
          send={async (body) => void (await store.taskAction(id, 'check.add', { body }))}
        />
      )}
    </PaneSection>
  );
}
