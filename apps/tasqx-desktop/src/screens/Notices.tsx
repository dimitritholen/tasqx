import { useConnection } from '../api';
import { usePane } from '../shell/pane';
import { useRoute } from '../shell/router';
import { UpdateNotice } from '../shell/UpdateNotice';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { LeftText } from './LeftText';
import { storeOf } from '../state/draftOwner';
import { StoreName } from './StoreName';
import { typedElsewhere, unansweredElsewhere, unansweredNames } from './lost';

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

/** The same of writes to another store, which is named: that is where to check, so nothing here ends it (D336, D348). */
function UnansweredElsewhere() {
  const { state } = useStore();
  return unansweredElsewhere(state).map(({ key, name, label }) => (
    <div className="edit-notice unanswered-notice" role="alert" key={key}>
      <p>
        What you sent <Destination label={label} /> got no answer: {name}. It may already be saved there, so open that store to check
        before you try again.
      </p>
    </div>
  ));
}

function Destination({ label }: { label: string }) {
  const store = storeOf(label);
  if (store === null) return label;
  return (
    <>
      to <StoreName store={store} />
    </>
  );
}

/** What was typed for another store: no form of this one takes it, so it is here on every screen to copy or let go (D336). */
function TypedElsewhere() {
  const { state, store } = useStore();
  return typedElsewhere(state).map(({ owner, from, at, what, text }) => (
    <LeftText
      key={`${owner}/${from}/${at}`}
      name={what}
      said={`This was ${what}, which is not the store open now.`}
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
      <TypedElsewhere />
      <UpdateNotice />
    </>
  );
}
