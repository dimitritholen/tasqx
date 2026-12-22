import type { FormEvent } from 'react';

import type { TaskDetail } from '../api/types';
import { useRoute } from '../shell/router';
import { useStore } from '../state/store';
import { handled, INBOX, nextAfter, readOutcome } from '../state/triage';
import type { Inbox, Outcome } from '../state/triage';
import { useHeld, useLiveRead } from '../state/useLiveRead';
import { Button } from '../ui/primitives';
import { leftName, LeftText, typedFor } from './LeftText';
import { FieldNotice } from './FieldNotice';
import { inlineKeys, useFieldFocus } from './paneFocus';
import { PaneInput, usePaneText } from './PaneField';
import { NotTaken } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { setSelection } from './route';
import { TargetForm } from './TargetForm';
import type { TriageDesk } from './triageDesk';

/** The part of the pane about triage (#110): the form of a decision, and what became of a proposal that left the inbox. */

interface PartProps {
  task: TaskDetail;
  desk: TriageDesk;
}

/** Why not, which stays with the proposal as an annotation. It may be left out, as on the command line. */
function DeclineForm({ task, desk }: PartProps) {
  const { can, paused } = useWrites();
  const enabled = can('task.triage');
  const [reason, setReason] = usePaneText(task, 'decline', undefined, desk.reading.rev);
  const { busy, error, run } = useWrite(task.id, 'decline');
  const field = useFieldFocus(desk.byHand);
  const send = () => {
    if (enabled && !desk.busy && !desk.reading.changed) void run(() => desk.decide({ action: 'decline', reason }));
  };
  return (
    <form
      className="pane-add"
      aria-label={`Decline #${task.short_id}`}
      onKeyDown={inlineKeys(desk.close)}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        send();
      }}
    >
      <PaneInput
        field={field}
        label="Why not (optional)"
        placeholder={enabled ? 'Why not (optional)' : paused}
        value={reason}
        enabled={enabled}
        onChange={setReason}
        onSend={send}
      >
        {!desk.reading.changed && (
          <Button size="sm" type="submit" disabled={!enabled} aria-busy={busy || undefined} aria-label={`Decline #${task.short_id}`}>
            Decline
          </Button>
        )}
      </PaneInput>
      <FieldNotice field={field} error={error} reading={desk.reading} />
      <NotTaken method="task.triage" />
      <p className="pane-hint">The reason is kept as an annotation. Reopen brings the proposal back.</p>
    </form>
  );
}

function DuplicateForm({ task, desk }: PartProps) {
  return (
    <TargetForm
      task={task}
      kind="duplicate"
      name={`Mark #${task.short_id} a duplicate`}
      method="task.triage"
      label="The task it repeats"
      placeholder="The task it repeats: #12, or words of its title"
      verb="Mark duplicate"
      doing="mark this a duplicate of it"
      autoFocus={desk.byHand}
      onEscape={desk.close}
      reading={desk.reading}
      send={(of) => desk.decide({ action: 'duplicate', of })}
    >
      <p className="pane-hint">This closes the proposal. Its annotations move to that task.</p>
    </TargetForm>
  );
}

/** That the proposal was decided on already, how, and the way on to the next one. */
function Handled({ task }: { task: TaskDetail }) {
  const { screen } = useRoute();
  const { data } = useLiveRead<Outcome>('triage-outcome', task.id, 'triage', (client) => readOutcome(client, task.id));
  const next = nextAfter(useHeld<Inbox>(INBOX).data?.tasks ?? [], task.short_id);
  const how = data?.task === task.id ? data.how : null;
  return (
    <div className="edit-notice">
      <p role="status">{handled(task, how)}</p>
      {screen === 'triage' && next !== null && (
        <div className="edit-buttons">
          <Button size="sm" onClick={() => setSelection(next)}>
            Next proposal
          </Button>
        </div>
      )}
    </div>
  );
}

/** What was typed for a decision that somebody else took first. */
function LeftDecision({ task }: { task: TaskDetail }) {
  const { state, store } = useStore();
  const left = typedFor(state.paneText, (text) => text.task.id === task.id && ['decline', 'duplicate'].includes(text.kind));
  return left.map((typed) => (
    <LeftText
      key={typed.kind}
      name={`${leftName(typed)} for #${task.short_id}`}
      said={`This was ${leftName(typed)}, and #${task.short_id} is not in triage any more.`}
      text={typed.text}
      onDiscard={() => store.fields.setText(task.id, typed.kind, null)}
    />
  ));
}

export function TriagePart({ task, desk }: PartProps) {
  const { screen } = useRoute();
  const { triageSaid } = useStore().state;
  const mine = triageSaid?.task === task.id;
  // While our own decision is out, it is us the proposal leaves triage for.
  const left = task.status !== 'triage' && !desk.busy;
  return (
    <div className="pane-triage" data-focus-group="actions">
      {desk.offered && desk.form === 'decline' && <DeclineForm task={task} desk={desk} />}
      {desk.offered && desk.form === 'duplicate' && <DuplicateForm task={task} desk={desk} />}
      {left && (desk.tooLate || (screen === 'triage' && !mine)) && <Handled task={task} />}
      {left && <LeftDecision task={task} />}
      <p className="pane-said" role="status">
        {mine && screen !== 'triage' ? triageSaid.text : null}
      </p>
    </div>
  );
}
