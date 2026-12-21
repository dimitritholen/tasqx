import { useEffect, useRef, useState } from 'react';

import type { Check, TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { Button } from '../ui/primitives';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, excerpt, isChord, ItemButton, PaneSection, Refusal, useDisclosure, usePaneText, useWrite, useWrites } from './paneWrites';

/**
 * The task's checks (D138): claims tasqx stores and never runs. Each is marked
 * open, passed or failed, with the evidence for it, or removed (#113).
 */

type State = Check['state'];

const same = (check: Check) => (now: TaskDetail) =>
  now.checks.some((other) => other.id === check.id && other.body === check.body && other.state === check.state && other.evidence === check.evidence);

/** Evidence for something other than a pass: a pass would keep it, so that is decided in the form. */
const needsForm = (check: Check) => check.state !== 'passed' && check.evidence !== null;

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
      aria-label={`${check.state === 'passed' ? 'Reopen check' : needsForm(check) ? 'Mark passed…' : 'Mark passed'}: ${check.body}`}
      disabled={disabled}
      onClick={onToggle}
    >
      {glyph}
    </button>
  );
}

const MARKS: { state: State; label: string }[] = [
  { state: 'passed', label: 'Passed' },
  { state: 'failed', label: 'Failed' },
  { state: 'open', label: 'Open' },
];

/**
 * Marking with evidence. The daemon keeps the old evidence when none is sent
 * and has no way to clear it, so the field starts empty, the old text stays in
 * the row above it, and the form says which of the two will happen.
 */
function MarkForm({ task, check, focus, onClose }: { task: TaskDetail; check: Check; focus: boolean; onClose: () => void }) {
  const { store } = useStore();
  const { writable } = useWrites();
  const { busy, error, run } = useWrite();
  const key = `${task.short_id}:evidence:${check.id}`;
  const [text, setText] = usePaneText(key);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (focus) field.current?.focus();
  }, [focus]);

  async function mark(state: State): Promise<void> {
    if (!writable) return;
    const evidence = text.trim();
    const sent = await run(async () => {
      await store.guardedAction(
        task,
        'check.set',
        { check_id: check.id, state, ...(evidence === '' ? {} : { evidence }) },
        same(check),
      );
    });
    if (!sent || (store.getState().paneText[key]?.text ?? '') !== text) return;
    setText(null);
    onClose();
  }

  return (
    <div
      className="pane-edit"
      role="group"
      aria-label={`Mark check: ${check.body}`}
      onKeyDown={(event) => {
        // On one of its buttons `d` would complete the task the check is on.
        if (event.key !== 'Tab' && !isChord(event)) event.stopPropagation();
        if (event.key === 'Escape') onClose();
      }}
    >
      <div className="pane-field" data-off={writable ? undefined : 'true'}>
        <textarea
          ref={field}
          aria-label="Evidence"
          rows={2}
          placeholder={writable ? 'Evidence: what shows it (optional)' : 'Paused while offline'}
          value={text}
          readOnly={!writable}
          onChange={(event) => setText(event.target.value === '' ? null : event.target.value)}
        />
      </div>
      {check.evidence !== null && (
        <p className="pane-hint">{text.trim() === '' ? 'The evidence above stays with it.' : 'This replaces the evidence above.'}</p>
      )}
      <Refusal error={error} />
      <div className="edit-buttons">
        {MARKS.filter(({ state }) => state !== check.state || text.trim() !== '').map(({ state, label }) => (
          <Button key={state} size="sm" disabled={!writable} aria-busy={busy || undefined} onClick={() => void mark(state)}>
            {state === check.state ? `Still ${label.toLowerCase()}` : label}
          </Button>
        ))}
        <Button size="sm" variant="ghost" onClick={onClose}>
          Close
        </Button>
      </div>
    </div>
  );
}

function CheckRow({ task, check, ask }: { task: TaskDetail; check: Check; ask: Ask }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { error, run } = useWrite();
  const [typed] = usePaneText(`${id}:evidence:${check.id}`);
  const marking = useDisclosure(typed !== '');
  const name = excerpt(check.body);
  const openForm = marking.open ? marking.close : marking.toggle;
  const toggle = () => {
    if (needsForm(check)) return openForm();
    void run(async () => {
      await store.guardedAction(
        task,
        'check.set',
        { check_id: check.id, state: check.state === 'passed' ? 'open' : 'passed' },
        same(check),
      );
    });
  };
  return (
    <li className="pane-check" data-item data-state={check.state}>
      <CheckMark check={check} disabled={!writable} onToggle={offers('check.set') ? toggle : undefined} />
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
        {marking.open && <MarkForm task={task} check={check} focus={marking.byHand} onClose={marking.close} />}
        {ask.key === check.id && (
          <PaneAsk
            ask={ask}
            label={`Remove check: ${name}`}
            subject={JSON.stringify([check.body, check.state, check.evidence])}
            verb="Remove check"
            done="Removed the check."
            send={async () => void (await store.taskAction(id, 'check.remove', { check_id: check.id }))}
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

export function TaskChecks({ task }: { task: TaskDetail }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const [typed] = usePaneText(`${id}:check`);
  const adding = useDisclosure(typed !== '');
  const ask = useAsk((key) => task.checks.some((check) => check.id === key));
  const [had] = useState(task.checks.length > 0);
  const canAdd = offers('check.add');
  if (task.checks.length === 0 && !canAdd && !had) return null;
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
      {task.checks.length > 0 && (
        <ul className="pane-list">
          {task.checks.map((check) => (
            <CheckRow key={check.id} task={task} check={check} ask={ask} />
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
