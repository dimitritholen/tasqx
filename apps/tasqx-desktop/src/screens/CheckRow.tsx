import type { Check, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { checkSeen, evidenceOf, MarkForm } from './MarkForm';
import { PaneAsk } from './PaneAsk';
import type { Ask, Still } from './PaneAsk';
import { usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import type { Disclosure, Press } from './paneFocus';
import { excerpt } from './paneNames';
import { ItemButton, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { Quote } from './Quote';

export interface CheckRowProps {
  task: TaskDetail;
  check: Check;
  /** What tells its controls from those of a check that reads the same. */
  extra: string;
  ask: Ask;
}

/** Evidence for something other than a pass: a pass would keep it, so that is decided in the form. */
const needsForm = (check: Check) => check.state !== 'passed' && check.evidence !== null;

interface CheckMarkProps {
  check: Check;
  extra: string;
  onToggle?: (press: Press) => void;
  disabled: boolean;
}

/** The mark of a check. As a button it toggles: open or failed → passed, passed → open. */
function CheckMark({ check, extra, onToggle, disabled }: CheckMarkProps) {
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
      aria-label={`${check.state === 'passed' ? 'Reopen check' : needsForm(check) ? 'Mark passed…' : 'Mark passed'}: ${check.body}${extra}`}
      disabled={disabled}
      onClick={onToggle}
    >
      {glyph}
    </button>
  );
}

function RemoveCheck({ task, check, extra, ask }: CheckRowProps) {
  const { store } = useStore();
  async function send(still: Still): Promise<void> {
    await store.task.write(task.id, 'check.remove', { ref: task.id, check_id: check.id }, guardOn(task, checkSeen(check.id), still));
  }
  return (
    <PaneAsk
      ask={ask}
      label={`Remove check: ${excerpt(check.body)}${extra}`}
      subject={checkSeen(check.id)(task)}
      method="check.remove"
      verb="Remove check"
      done="Removed the check."
      send={send}
    >
      <p>
        Remove this {check.state} check from #{task.short_id}
        {check.evidence !== null && ', and its evidence'}? Undo does not bring it back.
      </p>
      <Quote text={check.evidence === null ? check.body : `${check.body}\n${check.evidence}`} />
    </PaneAsk>
  );
}

interface CheckLineProps extends Omit<CheckRowProps, 'task'> {
  marking: Disclosure;
  onMark: (press: Press) => void;
}

/** What the check says and what can be done with it, on one line. */
function CheckLine({ check, extra, ask, marking, onMark }: CheckLineProps) {
  const { offers, writable } = useWrites();
  const name = excerpt(check.body) + extra;
  return (
    <div className="pane-check-line">
      <p className="pane-check-body">{check.body}</p>
      <span className="item-acts">
        {offers('check.set') && (
          <ItemButton
            icon="edit"
            label={`Mark with evidence: ${name}`}
            buttonRef={marking.opener}
            expanded={marking.open}
            disabled={!writable}
            onClick={onMark}
          />
        )}
        {offers('check.remove') && (
          <ItemButton
            icon="trash"
            label={`Remove check: ${name}`}
            danger
            disabled={!writable}
            onClick={(event) => ask.ask(check.id, 'That check', event)}
          />
        )}
      </span>
    </div>
  );
}

export function CheckRow({ task, check, extra, ask }: CheckRowProps) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { error, run } = useWrite(task.id, `mark:${check.id}`);
  const [typed] = usePaneText(task, evidenceOf(check.id));
  const marking = useDisclosure(typed !== '');
  const mark = (press: Press) => (marking.open ? marking.close() : marking.toggle(press));
  const toggle = (press: Press) => {
    if (needsForm(check)) return mark(press);
    void run(async () => {
      const params = { ref: task.id, check_id: check.id, state: check.state === 'passed' ? 'open' : 'passed' };
      await store.task.write(task.id, 'check.set', params, guardOn(task, checkSeen(check.id)));
    });
  };
  return (
    <li className="pane-check" data-item data-state={check.state}>
      <CheckMark check={check} extra={extra} disabled={!writable} onToggle={offers('check.set') ? toggle : undefined} />
      <div className="pane-check-text">
        <CheckLine check={check} extra={extra} ask={ask} marking={marking} onMark={mark} />
        {check.state === 'failed' && <p className="pane-check-failed">failed</p>}
        {check.evidence !== null && <p className="pane-evidence">{check.evidence}</p>}
        <Refusal error={error} />
        {marking.open && <MarkForm task={task} check={check} extra={extra} focus={marking.byHand} onClose={marking.close} />}
        {ask.key === check.id && <RemoveCheck task={task} check={check} extra={extra} ask={ask} />}
      </div>
    </li>
  );
}
