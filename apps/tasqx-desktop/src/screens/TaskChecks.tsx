import { useState } from 'react';

import type { Check, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { Button } from '../ui/primitives';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { AddField, LeftText, PaneInput, typedFor, useFieldFocus, usePaneText } from './PaneField';
import { excerpt, inlineKeys, ItemButton, NotTaken, PaneSection, Refusal, tellApart, useDisclosure, useWrite, useWrites } from './paneWrites';

/**
 * The task's checks (D138): claims tasqx stores and never runs. Each is marked
 * open, passed or failed, with the evidence for it, or removed (#113).
 */

type State = Check['state'];

/** What the reader sees of a check: marking or removing it is decided on this. */
const seen = (id: string) => (task: TaskDetail) => {
  const check = task.checks.find((each) => each.id === id);
  return check === undefined ? undefined : JSON.stringify([check.body, check.state, check.evidence]);
};
const evidenceOf = (check: string) => `evidence:${check}`;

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
function MarkForm({ task, check, extra, focus, onClose }: { task: TaskDetail; check: Check; extra: string; focus: boolean; onClose: () => void }) {
  const { store } = useStore();
  const { can, paused } = useWrites();
  const enabled = can('check.set');
  const kind = evidenceOf(check.id);
  const { busy, error, run } = useWrite(task.id, kind);
  const [text, setText] = usePaneText(task, kind, check.body);
  const field = useFieldFocus(focus);

  async function mark(state: State): Promise<void> {
    if (!enabled) return;
    const evidence = text.trim();
    await run(async () => {
      const params = { ref: task.id, check_id: check.id, state, ...(evidence === '' ? {} : { evidence }) };
      await store.task.write(task.id, 'check.set', params, guardOn(task, seen(check.id)));
      if (store.task.sent(task.id, kind, text)) onClose();
    });
  }

  return (
    <div
      className="pane-edit"
      role="group"
      aria-label={`Mark check: ${check.body}${extra}`}
      onKeyDown={inlineKeys(onClose)}
    >
      <PaneInput
        field={field}
        label="Evidence"
        rows={2}
        placeholder={enabled ? 'Evidence: what shows it (optional)' : paused}
        value={text}
        enabled={enabled}
        onChange={setText}
      />
      <NotTaken method="check.set" />
      {check.evidence !== null && (
        <p className="pane-hint">{text.trim() === '' ? 'The evidence above stays with it.' : 'This replaces the evidence above.'}</p>
      )}
      <Refusal error={error} />
      <div className="edit-buttons">
        {MARKS.filter(({ state }) => state !== check.state || text.trim() !== '').map(({ state, label }) => (
          <Button key={state} size="sm" disabled={!enabled} aria-busy={busy || undefined} onClick={() => void mark(state)}>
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

function CheckRow({ task, check, extra, ask }: { task: TaskDetail; check: Check; extra: string; ask: Ask }) {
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
          onDiscard={() => store.task.setText(task.id, kind, null)}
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
