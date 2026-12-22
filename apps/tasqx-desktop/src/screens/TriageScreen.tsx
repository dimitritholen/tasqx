import { useEffect, useLayoutEffect, useRef } from 'react';
import type { RefObject } from 'react';

import { useConnection } from '../api';
import type { Proposal } from '../api/triage';
import { ReadAge } from '../charts/PanelError';
import { usePane } from '../shell/pane';
import { formatRoute, useRoute } from '../shell/router';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { INBOX, readInbox } from '../state/triage';
import type { Inbox } from '../state/triage';
import { useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { EmptyState, ErrorState, Skeleton } from '../ui/primitives';
import { routeStateOf, setSelection } from './route';
import { useListEntry } from './useListEntry';
import { useRowGrid } from './useRowGrid';

/**
 * The triage inbox (D238, #110): what was filed as a proposal, oldest first.
 * The pane beside it is that of every task and has the decisions, so a
 * proposal is read whole before it is decided on.
 */

const COLUMNS = ['#', 'Proposal', 'Filed by', 'Found on', 'Filed'];

/** The proposal the address names, read into the pane. */
function useSelection(): number | null {
  const { store } = useStore();
  const live = useConnection().state.status === 'live';
  const { sel } = routeStateOf(useRoute().query);
  useEffect(() => {
    if (store.getRoute().sel !== sel) store.setRoute({ sel });
    if (live && store.asked.sel !== sel) void store.selectTask(sel);
  }, [live, sel, store]);
  return sel;
}

function Head() {
  return (
    <div className="triage-row triage-head" role="row">
      {COLUMNS.map((column) => (
        <span role="columnheader" key={column}>
          {column}
        </span>
      ))}
    </div>
  );
}

/** Who filed it and where it was found stay empty when nobody said. */
function Cells({ proposal, now }: { proposal: Proposal; now: number }) {
  const { short_id, title, client, discovered_from: origin, created } = proposal;
  const filed = relativeTime(created, now);
  return (
    <>
      <span className="triage-id mono" role="gridcell">
        {short_id}
      </span>
      <span className="triage-title" role="gridcell" title={title}>
        <span className="cell-title">{title}</span>
      </span>
      <span className="triage-by" role="gridcell" title={client ?? undefined}>
        {client}
      </span>
      <span className="triage-origin" role="gridcell">
        {origin !== null && (
          // Not a stop of its own: the pane lists the same task among its links.
          <a tabIndex={-1} title={origin.title} href={formatRoute({ screen: 'tasks', query: { sel: String(origin.short_id) } })}>
            #{origin.short_id} {origin.title}
          </a>
        )}
      </span>
      <span className="triage-filed mono" role="gridcell" title={filed.absolute}>
        {filed.relative}
      </span>
    </>
  );
}

const keyOf = ({ short_id, created }: Proposal) => `${short_id} ${created}`;

/**
 * After a decision the focus is on the proposal that is selected next, so that
 * the next key is about that one. Where the pane covers the list, or the reader
 * went elsewhere meanwhile, it is left alone.
 */
function useFocusNext(list: RefObject<HTMLElement | null>, focusRow: (shortId: number) => void): void {
  const { triageSaid } = useStore().state;
  const seen = useRef(triageSaid);
  useLayoutEffect(() => {
    if (seen.current === triageSaid) return;
    seen.current = triageSaid;
    const next = triageSaid?.next;
    const active = document.activeElement;
    const inPane = active?.closest('.inspector') ?? null;
    const isFree = active === null || active === document.body || active.id === 'main-content';
    if (next === undefined || !(isFree || inPane !== null || list.current?.contains(active) === true)) return;
    if (next === null) document.getElementById('main-content')?.focus();
    else if (inPane?.hasAttribute('data-overlay') !== true) focusRow(next);
  }, [focusRow, list, triageSaid]);
}

function Proposals({ proposals, sel }: { proposals: Proposal[]; sel: number | null }) {
  const pane = usePane();
  const now = useNow(30_000);
  const { data: open } = useStore().state.selected;
  const list = useRef<HTMLDivElement>(null);
  const select = (at: number) => setSelection(proposals[at]?.short_id ?? null);
  const selected = proposals.find(({ short_id }) => short_id === sel);
  const read = (at: number) => {
    select(at);
    pane.open(grid.refs.current[at]);
  };
  const grid = useRowGrid(proposals.map(keyOf), { keys: ['Enter'], run: read, move: select, selected: selected && keyOf(selected) });
  useListEntry(grid.refs, () => proposals.findIndex(({ short_id }) => short_id === sel), select);
  useFocusNext(list, (shortId) => grid.refs.current[proposals.findIndex(({ short_id }) => short_id === shortId)]?.focus());
  if (proposals.length === 0) return <NothingWaiting />;
  return (
    <div className="table-pane triage-pane">
      <div ref={list} className="triage-grid" role="grid" aria-label="Proposals" onKeyDown={grid.onKeyDown}>
        <Head />
        {proposals.map((proposal, at) => (
          <div
            className="triage-row"
            role="row"
            key={keyOf(proposal)}
            {...grid.row(at)}
            aria-selected={proposal.short_id === sel}
            // Which task the pane's keys act on from here: the one that is read, by its uuid.
            data-task-id={open?.short_id === proposal.short_id ? open.id : undefined}
            onClick={() => select(at)}
          >
            <Cells proposal={proposal} now={now} />
          </div>
        ))}
      </div>
    </div>
  );
}

function NothingWaiting() {
  return (
    <EmptyState
      title="No proposals to decide on"
      message={
        <>
          What an agent files as a proposal lands here, and stays out of your working list until you accept it. File one with{' '}
          <span className="mono">tasqx add --triage</span>, or set <span className="mono">mcp.add_status = triage</span> to have a task land
          here first when the agent that adds it gives no status.
        </>
      }
    />
  );
}

export function TriageScreen() {
  const { state, store } = useStore();
  const live = useConnection().state.status === 'live';
  const sel = useSelection();
  const read = useLiveRead<Inbox>(INBOX, '', 'triage', (client) => readInbox(client, store));
  // What was done last is not news any more on the way back here.
  useEffect(() => () => store.sayTriage(null), [store]);

  function body() {
    if (read.data !== undefined) return <Proposals proposals={read.data.tasks} sel={sel} />;
    if (read.error !== null) return <ErrorState title="Could not load the proposals" error={read.error} onRetry={read.retry} />;
    if (!live) return <EmptyState title="Not connected" message="Connect to the tasqx daemon to see the proposals." />;
    return <Skeleton />;
  }

  const { total = 0, tasks = [] } = read.data ?? {};
  return (
    <div className="screen screen-wide">
      <p className="screen-lede">Proposals to accept or decline, oldest first. None is in your working list until you accept it.</p>
      <p className="triage-said" role="status">
        {state.triageSaid?.text}
      </p>
      <ReadAge read={read} />
      {body()}
      {total > tasks.length && <p className="muted">{`The oldest ${tasks.length} of ${total}. The next ones come as you decide.`}</p>}
    </div>
  );
}
