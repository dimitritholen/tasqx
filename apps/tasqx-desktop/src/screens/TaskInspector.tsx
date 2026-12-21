import { useEffect, useLayoutEffect, useRef } from 'react';
import type { ReactNode, RefObject } from 'react';

import { useStore } from '../state/store';
import { EmptyState, ErrorState, Skeleton } from '../ui/primitives';
import { useFocusKeeper } from './paneFocus';
import { TaskEditor } from './TaskEditing';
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

export function TaskInspector() {
  const { state, store } = useStore();
  const { data, loading, error } = state.selected;
  const { sel } = state.route;
  const root = useRef<HTMLDivElement>(null);
  const task = data !== null && data.short_id === sel ? data : null;
  // Until something answers to the number again, it is the task it was typed for.
  const draft = task !== null ? state.drafts[task.id] : Object.values(state.drafts).find((each) => each.shortId === sel);
  // Which task this is, whatever number it goes by.
  const subject = task?.id ?? draft?.id ?? sel;
  useFocusKeeper(root);
  useEditFocus(root, subject, draft !== undefined);
  // The next task starts at its top, not where the last one was scrolled to.
  useEffect(() => {
    const body = root.current?.querySelector('.pane-b');
    for (const scroller of [root.current, body]) if (scroller != null) scroller.scrollTop = 0;
  }, [subject]);

  const waiting = sel !== null && draft === undefined && error === null && task === null;
  let content: ReactNode;
  if (sel === null) {
    content = <EmptyState title="Nothing selected" message="Pick a row to see its details here." />;
  } else if (draft !== undefined) {
    // A draft outlives a failed read, a reconnect and a deleted task: only the
    // user lets it go.
    content = <TaskEditor draft={draft} server={draft.gone ? null : task} />;
  } else if (error?.code === 'not_found') {
    // Asking again cannot bring a task back, and it takes no more actions; one
    // that only left the list still answers and is shown as it is now (D307).
    content = (
      <>
        <EmptyState
          title={`No task #${sel}`}
          message={
            <>
              It was removed elsewhere, or never existed. <span className="mono">{error.code}</span> {error.message}
            </>
          }
        />
        <LeftForGoneTask sel={sel} task={null} />
      </>
    );
  } else if (error !== null) {
    content = <ErrorState title={`Could not load #${sel}`} error={error} onRetry={() => void store.selectTask(sel)} />;
  } else if (task === null) {
    content = <LoadingPane id={sel} />;
  } else {
    // Keyed on the task: a refusal or an open field never carries over to the next one.
    content = <TaskView key={task.id} task={task} loading={loading} root={root} />;
  }
  return (
    <div
      ref={root}
      className="task-pane"
      tabIndex={-1}
      data-subject={subject ?? undefined}
      // Row actions act on what the pane shows: never on a task that is still being edited, read or gone.
      data-task-subject={task !== null && draft === undefined && error === null ? task.short_id : undefined}
      aria-busy={waiting || loading || undefined}
    >
      {/* On a short window the pane scrolls whole: this stays, and says which task the keys act on. */}
      {(task !== null || draft !== undefined) && (
        <div className="pane-bar" aria-hidden="true">
          <span className="pane-id">#{sel}</span>
          <span className="pane-bar-title">{task?.title ?? draft?.base.title}</span>
        </div>
      )}
      {content}
    </div>
  );
}
