import type { RefObject } from 'react';

import type { GitRef, TaskDetail } from '../api/types';
import type { MenuItem } from './MoreActions';
import { usePaneKeys } from './paneFocus';
import { OpenOutcome, PaneSection } from './paneParts';
import { useWrites } from './paneWrites';
import { CancelAsk, isClosed, useCancelAsk } from './TaskCancel';
import { TaskChecks } from './TaskChecks';
import { TaskFacts } from './TaskFacts';
import { TaskHeader } from './TaskHeader';
import { LeftForGoneTask } from './TaskLeft';
import { TaskLinks } from './TaskLinks';
import { NoteComposer, TaskNotes } from './TaskNotes';

/** One task in the pane: its head, and the sections under it (D329). */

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

export function TaskView({ task, loading, root }: { task: TaskDetail; loading: boolean; root: RefObject<HTMLElement | null> }) {
  const { offers } = useWrites();
  const cancel = useCancelAsk(task);
  usePaneKeys(root, task.id);
  const more: MenuItem[] = [];
  if (offers('tag.add')) more.push({ label: 'Add a tag', run: () => openIn(root, 'tag') });
  if (offers('check.add')) more.push({ label: 'Add a check', run: () => openIn(root, 'check') });
  if (offers('dependency.add') || offers('link.add')) more.push({ label: 'Add a blocker or link', run: () => openIn(root, 'link') });
  if (offers('task.cancel') && !isClosed(task)) {
    more.push({ label: 'Cancel task…', danger: true, run: () => cancel.ask('cancel', `#${task.short_id}`) });
  }
  return (
    <>
      <TaskHeader task={task} more={more} />
      <div className="pane-b">
        {/* Here and not in the head: the head does not scroll, and the answers have to stay in reach. */}
        <div className="pane-cancel" data-focus-group="actions">
          {cancel.key !== null && <CancelAsk task={task} ask={cancel} />}
          <p className="pane-said" role="status">
            {cancel.said}
          </p>
        </div>
        <OpenOutcome task={task.id} />
        <LeftForGoneTask sel={task.short_id} task={task.id} />
        <TaskFacts task={task} />
        <TaskChecks task={task} />
        <TaskLinks task={task} />
        <GitRefs refs={task.git_refs ?? []} />
        <TaskNotes task={task} busy={loading} />
        <NoteComposer task={task} />
      </div>
    </>
  );
}
