import { useEffect, useLayoutEffect, useRef } from 'react';
import type { RefObject } from 'react';

import { useConnection } from '../api';
import type { ApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import type { TaskDraft } from '../state/edit';
import { useStore } from '../state/store';
import { EmptyState, ErrorState, Skeleton } from '../ui/primitives';
import { useFocusKeeper } from './paneFocus';
import { TaskEditor } from './TaskEditing';
import { NotReadYet } from './NotReadYet';
import { Unanswered } from './paneParts';
import { SelectionPane } from './SelectionPane';
import { useSeveral } from './selecting';
import { LeftForGoneTask } from './TaskLeft';
import { TaskView } from './TaskView';

/**
 * The one inspector: everything `task.get` answers about the selected task.
 * The selection lives in the route, so this reads the store rather than a
 * prop — dashboard and Tasks show the same task, and a resync reloads it.
 */

/** The pane's own frame, so nothing moves when the task lands in it. */
function LoadingPane({ id }: { id: number }) {
  return (
    <>
      <header className="pane-h">
        <div className="pane-crumbs">#{id}</div>
        <h2 data-focus="title" tabIndex={-1} aria-label={`Loading #${id}`}>
          <Skeleton width="70%" />
        </h2>
        <Skeleton width="45%" />
      </header>
      <div className="pane-b pane-loading">
        {Array.from({ length: 6 }, (_, row) => (
          <Skeleton key={row} width="80%" />
        ))}
      </div>
    </>
  );
}

function GonePane({ sel, error }: { sel: number; error: ApiError }) {
  return (
    <>
      <EmptyState
        title={`No task #${sel}`}
        message={
          <>
            It was removed elsewhere, or never existed. <span className="mono">{error.code}</span> {error.message}
          </>
        }
      />
      <LeftForGoneTask sel={sel} />
    </>
  );
}

/** Opening the form puts focus in its first field; leaving it gives focus back to Edit. */
function useEditFocus(root: RefObject<HTMLElement | null>, sel: string | number | null, editing: boolean): void {
  const was = useRef({ sel, editing });
  useLayoutEffect(() => {
    const before = was.current;
    was.current = { sel, editing };
    if (before.sel !== sel || before.editing === editing) return;
    const active = document.activeElement;
    if (editing) root.current?.querySelector<HTMLElement>('form input')?.focus();
    else if (active === null || active === document.body) root.current?.querySelector<HTMLElement>('[data-focus="edit"]')?.focus();
  }, [editing, root, sel]);
}

interface PaneContentProps {
  /** The task that has the selected number, once it is read. */
  task: TaskDetail | null;
  draft: TaskDraft | undefined;
  /** The daemon is away and no read is out. */
  away: boolean;
  root: RefObject<HTMLElement | null>;
}

/** What the pane shows of the selection: its edit, itself, or why there is neither. */
function PaneContent({ task, draft, away, root }: PaneContentProps) {
  const { state, store } = useStore();
  const { loading, error } = state.selected;
  const { sel } = state.route;
  if (sel === null) return <EmptyState title="Nothing selected" message="Pick a row to see its details here." />;
  // A draft outlives a failed read, a reconnect and a deleted task: only the user lets it go.
  if (draft !== undefined) return <TaskEditor draft={draft} server={draft.gone ? null : task} />;
  // Asking again cannot bring a task back, and it takes no more actions; one
  // that only left the list still answers and is shown as it is now (D307).
  if (error?.code === 'not_found') return <GonePane sel={sel} error={error} />;
  if (away && task === null) return <NotReadYet name={`#${sel}`} />;
  // Offline a read that got no answer says nothing of what is held.
  if (error !== null && !away) return <ErrorState title={`Could not load #${sel}`} error={error} onRetry={() => void store.selectTask(sel)} />;
  if (task === null) return <LoadingPane id={sel} />;
  // Keyed on the task: a refusal or an open field never carries over to the next one.
  return <TaskView key={task.id} task={task} loading={loading} root={root} />;
}

/** The pane of one task, or of several while more are selected. In one frame, which keeps the focus when the one becomes the other. */
export function TaskInspector() {
  const { state } = useStore();
  const several = useSeveral().rows.length > 0;
  const { data, loading, error } = state.selected;
  const { sel } = state.route;
  const root = useRef<HTMLDivElement>(null);
  const task = data !== null && data.short_id === sel ? data : null;
  // Until something answers to the number again, it is the task it was typed for.
  const draft = task !== null ? state.drafts[task.id] : Object.values(state.drafts).find((each) => each.shortId === sel);
  // Which task this is, whatever number it goes by.
  const subject = several ? 'selection' : (task?.id ?? draft?.id ?? sel);
  useFocusKeeper(root);
  useEditFocus(root, subject, draft !== undefined && !several);
  // The next task starts at its top, not where the last one was scrolled to.
  useEffect(() => {
    const body = root.current?.querySelector('.pane-b');
    for (const scroller of [root.current, body]) if (scroller != null) scroller.scrollTop = 0;
  }, [subject]);

  const away = useConnection().state.offline && !loading;
  const waiting = sel !== null && draft === undefined && error === null && task === null && !away;
  return (
    <div
      ref={root}
      className="task-pane"
      tabIndex={-1}
      data-subject={subject ?? undefined}
      // Row actions act on what the pane shows: never on a task that is still being edited, read or gone.
      data-task-subject={!several && task !== null && draft === undefined && error === null ? task.short_id : undefined}
      aria-busy={waiting || loading || undefined}
    >
      {/* On a short window the pane scrolls whole: this stays, and says which task the keys act on. */}
      {!several && (task !== null || draft !== undefined) && (
        <div className="pane-bar" aria-hidden="true">
          <span className="pane-id">#{sel}</span>
          <span className="pane-bar-title">{task?.title ?? draft?.base.title}</span>
        </div>
      )}
      {several ? <SelectionPane /> : <PaneContent task={task} draft={draft} away={away} root={root} />}
      {!several && typeof subject === 'string' && <Unanswered task={subject} />}
    </div>
  );
}
