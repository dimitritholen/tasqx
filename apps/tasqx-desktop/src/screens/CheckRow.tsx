import type { Check, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { evidenceOf, seen } from './checkParts';
import { MarkForm } from './MarkForm';
import { PaneAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { usePaneText } from './PaneField';
import { useDisclosure } from './paneFocus';
import { excerpt } from './paneNames';
import { ItemButton, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** Evidence for something other than a pass: a pass would keep it, so that is decided in the form. */
const needsForm = (check: Check) => check.state !== 'passed' && check.evidence !== null;

/** The mark of a check. As a button it toggles: open or failed → passed, passed → open. */
function CheckMark({ check, extra, onToggle, disabled }: { check: Check; extra: string; onToggle?: () => void; disabled: boolean }) {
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

export function CheckRow({ task, check, extra, ask }: { task: TaskDetail; check: Check; extra: string; ask: Ask }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { error, run } = useWrite(task.id, `mark:${check.id}`);
  const [typed] = usePaneText(task, evidenceOf(check.id));
  const marking = useDisclosure(typed !== '');
  const name = excerpt(check.body) + extra;
  const openForm = marking.open ? marking.close : marking.toggle;
  const toggle = () => {
    if (needsForm(check)) return openForm();
    void run(async () => {
      const params = { ref: task.id, check_id: check.id, state: check.state === 'passed' ? 'open' : 'passed' };
      await store.task.write(task.id, 'check.set', params, guardOn(task, seen(check.id)));
    });
  };
  return (
    <li className="pane-check" data-item data-state={check.state}>
      <CheckMark check={check} extra={extra} disabled={!writable} onToggle={offers('check.set') ? toggle : undefined} />
      <div className="pane-check-text">
        <div className="pane-check-line">
          <p className="pane-check-body">{check.body}</p>
          {offers('check.set') && (
            <ItemButton
              icon="edit"
              label={`Mark with evidence: ${name}`}
              buttonRef={marking.opener}
              expanded={marking.open}
              disabled={!writable}
              onClick={openForm}
            />
          )}
          {offers('check.remove') && (
            <ItemButton
              icon="trash"
              label={`Remove check: ${name}`}
              danger
              disabled={!writable}
              onClick={() => ask.ask(check.id, 'That check')}
            />
          )}
        </div>
        {check.state === 'failed' && <p className="pane-check-failed">failed</p>}
        {check.evidence !== null && <p className="pane-evidence">{check.evidence}</p>}
        <Refusal error={error} />
        {marking.open && <MarkForm task={task} check={check} extra={extra} focus={marking.byHand} onClose={marking.close} />}
        {ask.key === check.id && (
          <PaneAsk
            ask={ask}
            label={`Remove check: ${name}`}
            subject={seen(check.id)(task)}
            method="check.remove"
            verb="Remove check"
            done="Removed the check."
            send={async () => {
              await store.task.write(task.id, 'check.remove', { ref: task.id, check_id: check.id }, guardOn(task, seen(check.id)));
            }}
          >
            <p>
              Remove this {check.state} check from #{id}
              {check.evidence !== null && ', and its evidence'}? Undo does not bring it back.
            </p>
            <p className="pane-ask-quote">
              {check.body}
              {check.evidence !== null && `\n${check.evidence}`}
            </p>
          </PaneAsk>
        )}
      </div>
    </li>
  );
}
