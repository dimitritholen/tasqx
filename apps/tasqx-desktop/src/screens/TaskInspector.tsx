import { useEffect, useLayoutEffect, useRef } from 'react';
import type { ReactNode, RefObject } from 'react';

import type { GitRef, TaskDetail } from '../api/types';
import { useStore } from '../state/store';
import { EmptyState, ErrorState, Skeleton } from '../ui/primitives';
import { useFocusKeeper, usePaneKeys } from './paneFocus';
import { PaneSection, useWrites } from './paneWrites';
import { TaskChecks } from './TaskChecks';
import { TaskEditor } from './TaskEditing';
import { TaskFacts, TaskHeader } from './TaskHeader';
import type { MenuItem } from './TaskHeader';
import { TaskLinks } from './TaskLinks';
import { NoteComposer, TaskNotes } from './TaskNotes';

/**
 * The one inspector: everything `task.get` answers about the selected task.
 * The selection lives in the route, so this reads the store rather than a
 * prop — dashboard and Tasks show the same task, and a resync reloads it.
 */

/** Where the work went (D239), spelled as `tasqx show` spells it. */
function GitRefs({ refs }: { refs: GitRef[] }) {
  if (refs.length === 0) return null;
  return (
    <PaneSection name="git" label="Git">
      <ul className="pane-list pane-git">
        {refs.map((g) => (
          <li key={g.id}>{g.kind === 'commit' ? `commit ${g.ref}` : `${g.kind} ${g.ref} · ${g.state}`}</li>
        ))}
      </ul>
    </PaneSection>
  );
}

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

/** What the ••• menu opens: a section's own "+" button, wherever the pane is scrolled to. */
function openIn(root: RefObject<HTMLElement | null>, what: string): void {
  const button = root.current?.querySelector<HTMLButtonElement>(`[data-opens="${what}"]`);
  if (button == null) return;
  if (button.getAttribute('aria-expanded') === 'true') {
    button.closest('[data-focus-group]')?.querySelector<HTMLElement>('.pane-add textarea')?.focus();
  } else {
    button.click();
  }
}

function TaskView({ task, loading, root }: { task: TaskDetail; loading: boolean; root: RefObject<HTMLElement | null> }) {
  const { offers } = useWrites();
  usePaneKeys(root, task.short_id);
  const more: MenuItem[] = [];
  if (offers('tag.add')) more.push({ label: 'Add a tag', run: () => openIn(root, 'tag') });
  if (offers('check.add')) more.push({ label: 'Add a check', run: () => openIn(root, 'check') });
  if (offers('dependency.add') || offers('link.add')) more.push({ label: 'Add a blocker or link', run: () => openIn(root, 'link') });
  return (
    <>
      <TaskHeader task={task} more={more} />
      <div className="pane-b">
        <TaskFacts task={task} />
        <TaskChecks task={task} />
        <TaskLinks task={task} />
        <GitRefs refs={task.git_refs ?? []} />
        <TaskNotes task={task} busy={loading} />
        <NoteComposer task={task.short_id} />
      </div>
    </>
  );
}

/** Opening the form puts focus in its first field; leaving it gives focus back to Edit. */
function useEditFocus(root: RefObject<HTMLElement | null>, sel: number | null, editing: boolean): void {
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
  const draft = sel === null ? undefined : state.drafts[sel];
  const task = data !== null && data.short_id === sel ? data : null;
  useFocusKeeper(root);
  useEditFocus(root, sel, draft !== undefined);
  // The next task starts at its top, not where the last one was scrolled to.
  useEffect(() => {
    const body = root.current?.querySelector('.pane-b');
    for (const scroller of [root.current, body]) if (scroller != null) scroller.scrollTop = 0;
  }, [sel]);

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
      <EmptyState
        title={`No task #${sel}`}
        message={
          <>
            It was removed elsewhere, or never existed. <span className="mono">{error.code}</span> {error.message}
          </>
        }
      />
    );
  } else if (error !== null) {
    content = <ErrorState title={`Could not load #${sel}`} error={error} onRetry={() => void store.selectTask(sel)} />;
  } else if (task === null) {
    content = <LoadingPane id={sel} />;
  } else {
    // Keyed on the task: a refusal or an open field never carries over to the next one.
    content = <TaskView key={task.short_id} task={task} loading={loading} root={root} />;
  }
  return (
    <div
      ref={root}
      className="task-pane"
      tabIndex={-1}
      data-subject={sel ?? undefined}
      // Row actions act on what the pane shows: never on a task that is still being edited, read or gone.
      data-task-subject={task !== null && draft === undefined && error === null ? task.short_id : undefined}
      aria-busy={waiting || loading || undefined}
    >
      {content}
    </div>
  );
}
