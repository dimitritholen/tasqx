import type { ReactNode } from 'react';

import type { TaskDetail } from '../api/types';
import { clock, dueDate, dueDay, elapsed, isOverdue, relativeHere } from '../state/due';
import { relativeTime } from '../state/relative';
import { ClaimedError } from '../state/guard';
import { ACTIONS } from '../state/openTask';
import { stalledFacts, stalledOf } from '../state/stalled';
import { selectRowById, useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { cx, IconButton } from '../ui/primitives';
import { useCopy } from './LeftText';
import { MoreActions } from './MoreActions';
import type { MenuItem } from './MoreActions';
import { Action } from './PaneAction';
import type { ActionProps } from './PaneAction';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { useOverflow } from './Quote';
import { isClosed } from './TaskCancel';
import { usePaneClock } from './TaskFacts';
import { UrgencyMeter } from './UrgencyMeter';
import { TriageActions } from './TriageActions';
import type { TriageDesk } from './triageDesk';

/** The top of the task pane: which task, how it stands and what can be done (D329). */

function Chip({
  tone,
  icon,
  title,
  children,
}: {
  tone?: 'run' | 'warn' | 'blocked';
  icon?: IconName;
  title?: string;
  children: ReactNode;
}) {
  return (
    <span className={cx('chip', tone !== undefined && `chip-${tone}`)} title={title}>
      {icon !== undefined && <Icon name={icon} size={12} />}
      {children}
    </span>
  );
}

/** How long it runs, or that nobody made progress on it (D359). Only the list says that, so it is of the task's row there. */
function ClockChip({ task, started }: { task: TaskDetail; started: number }) {
  const { now, since } = usePaneClock();
  const row = selectRowById(useStore().state, task.id);
  const stalled = stalledOf({ ...task, stalled_since: row?.stalled_since }, now);
  if (stalled !== null) return <Chip tone="warn">{stalledFacts(stalled).join(' · ')}</Chip>;
  return (
    <Chip tone="run" icon="play">
      {since === null ? `Running ${elapsed(now - started)}` : `Ran ${elapsed(now - started)} by ${clock(since)}`}
    </Chip>
  );
}

function StateChips({ task }: { task: TaskDetail }) {
  const { now } = usePaneClock();
  const started = task.active_since === null ? NaN : Date.parse(task.active_since);
  const running = !isClosed(task) && !Number.isNaN(started);
  const late = isOverdue(task, now);
  return (
    <div className="pane-state">
      {running ? (
        <ClockChip task={task} started={started} />
      ) : (
        <Chip>{task.status}</Chip>
      )}
      {task.blocked && !isClosed(task) && <Chip tone="blocked">blocked</Chip>}
      {!isClosed(task) && task.due !== null && (
        <Chip tone={late ? 'warn' : undefined} icon="calendar" title={dueDate(task.due) ?? relativeTime(task.due).absolute}>
          due {late ? relativeHere(task.due, now) : dueDay(task.due, now)}
        </Chip>
      )}
      <span className="chip">
        <UrgencyMeter urgency={task.urgency} priority={task.priority} />
      </span>
    </div>
  );
}

/** Copies what one pastes into a commit or a chat. There is no address to link to: the app has no URL scheme. */
function CopyTask({ task }: { task: TaskDetail }) {
  const [said, copy] = useCopy();
  return (
    <>
      <span role="status">{said}</span>
      <IconButton
        className="pane-copy"
        icon="copy"
        label={`Copy #${task.short_id} and its title`}
        onClick={() => copy(`#${task.short_id} ${task.title}`)}
      />
    </>
  );
}

interface HeaderProps {
  task: TaskDetail;
  more: MenuItem[];
  triage: TriageDesk;
}

/** Edit, the timer and the lifecycle, or for a proposal what can be decided of it, each shown only if the daemon publishes it. */
function TaskActions({ task, more: items, triage }: HeaderProps) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { busy, error } = useWrite(task.id, ACTIONS);
  const id = task.short_id;
  const action = (method: string, looks: Omit<ActionProps, 'onPress' | 'busy'>) =>
    offers(method) && <Action key={method} {...looks} busy={busy} onPress={() => void store.task.press(task, method)} />;

  return (
    <div data-focus-group="actions">
      <div className="pane-actions">
        {triage.offered ? (
          <TriageActions desk={triage} />
        ) : isClosed(task) ? (
          action('task.reopen', { label: 'Reopen', icon: 'play', primary: true })
        ) : (
          <>
            {task.active_since === null
              ? action('task.start', { label: `Start #${id}`, icon: 'play', letter: 's' })
              : action('task.stop', { label: `Stop #${id}`, icon: 'stop', letter: 's' })}
            {action('task.done', { label: 'Done', icon: 'check', letter: 'd', primary: true })}
          </>
        )}
        {offers('task.modify') && <Action label="Edit" icon="edit" letter="e" focus="edit" onPress={() => store.edits.open(task)} />}
        {items.length > 0 && <MoreActions task={id} items={items} disabled={!writable} />}
      </div>
      {!writable && <p className="pane-paused">Paused while offline · reading still works</p>}
      {/* A claim is asked about, in the body: there the answers stay in reach. */}
      <Refusal error={error instanceof ClaimedError ? null : (error ?? triage.refusal)} />
    </div>
  );
}

/** The title. Longer than its four lines it scrolls, and is then a stop for the keyboard to do so. */
function Title({ text }: { text: string }) {
  const { ref, scrolls, more, onScroll } = useOverflow<HTMLHeadingElement>(text);
  return (
    <h2 ref={ref} data-focus="title" data-more={more || undefined} tabIndex={scrolls ? 0 : -1} onScroll={onScroll}>
      {text}
    </h2>
  );
}

export function TaskHeader({ task, more, triage }: HeaderProps) {
  return (
    <header className="pane-h">
      <div className="pane-crumbs">
        <span className="pane-id">#{task.short_id}</span>
        {task.project !== null && <span className="pane-project">{task.project}</span>}
        <span className="pane-grow" />
        <CopyTask task={task} />
      </div>
      <Title text={task.title} />
      <StateChips task={task} />
      <TaskActions task={task} more={more} triage={triage} />
    </header>
  );
}
