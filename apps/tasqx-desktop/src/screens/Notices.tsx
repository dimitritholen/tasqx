import { useConnection } from '../api';
import { usePane } from '../shell/pane';
import { useRoute } from '../shell/router';
import { UpdateNotice } from '../shell/UpdateNotice';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { ClaimAsk } from './ClaimAsk';
import { LeftText } from './LeftText';
import { SyncNotice } from './SyncNotice';
import { wentTo } from '../state/draftOwner';
import { ClaimedError } from '../state/guard';
import { ACTIONS } from '../state/openTask';
import { WentTo } from './StoreName';
import { refusedPresses, typedElsewhere, unansweredElsewhere, unansweredNames } from './lost';
import { Refusal } from './paneParts';

/** The task whose own pane is on screen: that says itself what of it got no answer. One that could not be read shows nothing of it. */
function useTaskShown(): string | null {
  const { state } = useStore();
  const { shown } = usePane();
  const { screen } = useRoute();
  const { memoryDetail: memory, selected } = state;
  if (!shown) return null;
  if (screen === 'memory') return memory.error === null && state.memorySelection?.kind === 'annotation' ? (memory.data.task?.id ?? null) : null;
  return ['tasks', 'triage', 'dashboard', 'charts'].includes(screen) && selected.error === null ? (selected.data?.id ?? null) : null;
}

/** The task whose pane says what was refused of a press on it: not while it is edited, nor where Memory shows an annotation of it. */
function useActionsShown(): string | null {
  const { state } = useStore();
  const { screen } = useRoute();
  const shown = useTaskShown();
  return shown === null || screen === 'memory' || state.drafts[shown] !== undefined ? null : shown;
}

/** The writes that got no answer and that nothing else on screen says so of (D336). It ends as in the pane: by the reader. */
function UnansweredNotice() {
  const { store } = useStore();
  const shown = useTaskShown();
  // Only a store that is connected can be checked: until then nothing here ends it.
  const live = useConnection().state.status === 'live';
  const left = unansweredNames(store).filter(([key]) => key !== shown);
  return left.map(([key, name]) => (
    <div className="edit-notice unanswered-notice" role="alert" key={key}>
      <p>{`What you sent got no answer: ${name}. It may already be saved, so check before you try again.`}</p>
      {live ? (
        <Button size="sm" aria-label={`I have checked ${name}`} onClick={() => store.fields.checked(key)}>
          I have checked
        </Button>
      ) : null}
    </div>
  ));
}

/** What a key on a row or the running card asked for and did not get, or has to be asked about first, where no pane shows it (D368, D376). */
function PressRefused() {
  const { store } = useStore();
  const shown = useActionsShown();
  const refused = refusedPresses(store).filter(({ id }) => id !== shown);
  return refused.map(({ id, name, task, error }) =>
    error instanceof ClaimedError ? (
      <ClaimAsk error={error} name={task} key={`${id} ${error.row.claimed_by}`} />
    ) : (
      <Refusal error={error} key={id}>
        <p>{`Refused: ${name}.`}</p>
        <div className="edit-buttons">
          <Button size="sm" aria-label={`Dismiss the refusal of ${name}`} onClick={() => store.fields.settle(id, ACTIONS)}>
            Dismiss
          </Button>
        </div>
      </Refusal>
    ),
  );
}

/** The same of writes to another store, which is named: that is where to check, so nothing here ends it (D336, D348). */
function UnansweredElsewhere() {
  const { state } = useStore();
  return unansweredElsewhere(state).map(({ key, name, label }) => (
    <div className="edit-notice unanswered-notice" role="alert" key={key}>
      <p>
        What you <WentTo went="sent to" label={label} /> got no answer: {name}. It may already be saved there, so open that store to check
        before you try again.
      </p>
    </div>
  ));
}

/** What was typed for another store: no form of this one takes it, so it is here on every screen to copy or let go (D336). */
function TypedElsewhere() {
  const { state, store } = useStore();
  return typedElsewhere(state).map(({ owner, from, at, what, label, text }) => (
    <LeftText
      key={`${owner}/${from}/${at}`}
      name={`${what}, ${wentTo('typed for', label)}`}
      said={
        <>
          This was {what}, <WentTo went="typed for" label={label} />, which is not the store open now.
        </>
      }
      text={text}
      onDiscard={() => store.fields.dropElsewhere(owner, from, at)}
    />
  ));
}

/** What is said over every screen. */
export function Notices() {
  return (
    <>
      <UnansweredNotice />
      <UnansweredElsewhere />
      <PressRefused />
      <TypedElsewhere />
      <SyncNotice />
      <UpdateNotice />
    </>
  );
}
