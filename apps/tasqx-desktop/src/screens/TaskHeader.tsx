import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import { useConnection } from '../api';
import type { TaskDetail } from '../api/types';
import { calendarDay, clock, elapsed } from '../state/due';
import { durationMs, formatDuration, relativeTime } from '../state/relative';
import { useNow } from '../state/useNow';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, cx, IconButton } from '../ui/primitives';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { Refusal, useDisclosure, useWrite, useWrites } from './paneWrites';
import { isOverdue, UrgencyMeter, When } from './TaskTable';
import { TaskTags } from './TaskTags';

/** The top of the task pane: which task, how it stands, what can be done, and its facts (D329). */

/** Run times and "in 1h" move by the minute; a finer clock would only re-render. */
const TICK_MS = 15_000;

/** The clock the pane reads: stopped at the moment the daemon was last heard, while offline. */
function usePaneClock(): { now: number; since: number | null } {
  const { state } = useConnection();
  const now = useNow(TICK_MS);
  const since = state.status === 'live' ? null : state.offlineSince;
  return { now: since ?? now, since };
}

export function isClosed(task: TaskDetail): boolean {
  return task.status === 'done' || task.status === 'cancelled';
}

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

function StateChips({ task }: { task: TaskDetail }) {
  const { now, since } = usePaneClock();
  const started = task.active_since === null ? NaN : Date.parse(task.active_since);
  const running = !isClosed(task) && !Number.isNaN(started);
  const due = task.due === null ? NaN : Date.parse(task.due);
  const late = isOverdue(task, now);
  return (
    <div className="pane-state">
      {running ? (
        <Chip tone="run" icon="play">
          {since === null ? `Running ${elapsed(now - started)}` : `Ran ${elapsed(now - started)} by ${clock(since)}`}
        </Chip>
      ) : (
        <Chip>{task.status}</Chip>
      )}
      {task.blocked && !isClosed(task) && <Chip tone="blocked">blocked</Chip>}
      {!isClosed(task) && !Number.isNaN(due) && (
        <Chip tone={late ? 'warn' : undefined} icon="calendar" title={relativeTime(task.due).absolute}>
          due {late ? relativeTime(task.due, now).relative : calendarDay(due, now)}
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
  const [said, setSaid] = useState('');
  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(`#${task.short_id} ${task.title}`);
      setSaid('Copied');
    } catch {
      setSaid('Could not copy');
    }
  }
  useEffect(() => {
    if (said === '') return;
    const timer = setTimeout(() => setSaid(''), 2000);
    return () => clearTimeout(timer);
  }, [said]);
  return (
    <>
      <span role="status">{said}</span>
      <IconButton className="pane-copy" icon="copy" label={`Copy #${task.short_id} and its title`} onClick={() => void copy()} />
    </>
  );
}

export type MenuItem = { label: string; danger?: boolean; run: () => void };

/** The ••• menu: arrows move, Esc closes it alone, and focus goes back to its button. */
function MoreActions({ task, items, disabled }: { task: number; items: MenuItem[]; disabled: boolean }) {
  const { open, opener, toggle, close } = useDisclosure();
  const menu = useRef<HTMLDivElement>(null);
  const shown = open && !disabled;
  useEffect(() => {
    if (shown) menu.current?.querySelector('button')?.focus();
  }, [shown]);

  function onKeyDown(event: KeyboardEvent): void {
    // Nothing typed at the menu is a command for the task behind it.
    event.stopPropagation();
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      close();
      return;
    }
    const options = [...(menu.current?.querySelectorAll('button') ?? [])];
    const at = options.indexOf(document.activeElement as HTMLButtonElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: options.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    options.at(to % options.length)?.focus();
  }

  return (
    <div
      className="pane-more"
      onBlur={(event) => {
        if (shown && !event.currentTarget.contains(event.relatedTarget)) toggle();
      }}
    >
      <button
        ref={opener}
        type="button"
        className="icon-btn"
        aria-label={`More actions for #${task}`}
        aria-haspopup="menu"
        aria-expanded={shown}
        disabled={disabled}
        // The press would blur the menu shut first, and the click then reopen it.
        onPointerDown={(event) => shown && event.preventDefault()}
        onClick={toggle}
      >
        <Icon name="more" />
      </button>
      {shown && (
        <div className="pane-menu" role="menu" aria-label={`More actions for #${task}`} ref={menu} onKeyDown={onKeyDown}>
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={cx('pane-menu-item', item.danger && 'pane-menu-danger')}
              onClick={() => {
                close();
                item.run();
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

const NAMES_SHOWN = 3;

/** `#4, #9 and 2 more` */
function shortIds(ids: number[]): string {
  const shown = ids.slice(0, NAMES_SHOWN).map((id) => `#${id}`);
  const rest = ids.length - shown.length;
  if (rest > 0) return `${shown.join(', ')} and ${rest} more`;
  return shown.length < 2 ? shown.join('') : `${shown.slice(0, -1).join(', ')} and ${shown.at(-1)!}`;
}

/** What cancelling does to this task, so the yes is to that and nothing more (#109). */
function CancelAsk({ task, ask }: { task: TaskDetail; ask: Ask }) {
  const { store } = useStore();
  const id = task.short_id;
  return (
    <PaneAsk
      ask={ask}
      label={`Cancel #${id}`}
      subject={JSON.stringify([task.title, task.status, task.blocks, task.recurrence, task.claimed_by ?? null])}
      verb="Cancel task"
      keepLabel="Keep it open"
      done={`Cancelled #${id}.`}
      send={async () => {
        const { unblocked = [] } = await store.guardedAction<{ unblocked?: number[] }>(task, 'task.cancel');
        return unblocked.length === 0 ? `Cancelled #${id}.` : `Cancelled #${id}. No longer blocked: ${shortIds(unblocked)}.`;
      }}
    >
      <p>
        Cancel <strong>#{id} {task.title}</strong>? It leaves the working list and keeps everything on it; Reopen brings it back.
      </p>
      {task.active_since !== null && <p>It is running: the clock stops and its time is kept.</p>}
      {task.blocks.length > 0 && <p>It stops blocking {shortIds(task.blocks)}.</p>}
      {task.recurrence !== null && <p>It repeats, and no next one is made.</p>}
      {task.claimed_by != null && <p>{task.claimed_by} has claimed it.</p>}
    </PaneAsk>
  );
}

/** Edit, the timer and the lifecycle, each shown only if the daemon publishes it. */
function TaskActions({ task, more }: { task: TaskDetail; more: MenuItem[] }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { busy, error, run } = useWrite();
  const id = task.short_id;
  const ask = useAsk(
    () => !isClosed(task),
    (label) => `${label} is ${task.status} already; it was not cancelled from here.`,
  );
  const items: MenuItem[] =
    offers('task.cancel') && !isClosed(task)
      ? [...more, { label: 'Cancel task…', danger: true, run: () => ask.ask('cancel', `#${id}`) }]
      : more;
  const kbd = (key: string) =>
    writable && (
      <kbd className="kbd" aria-hidden="true">
        {key}
      </kbd>
    );
  const action = (method: string, label: string, icon: IconName, key?: string, primary = false) =>
    offers(method) && (
      <Button
        key={method}
        size="sm"
        variant={primary ? 'primary' : 'secondary'}
        disabled={!writable}
        aria-busy={busy || undefined}
        data-pane-key={key}
        aria-keyshortcuts={key}
        onClick={() => void run(async () => void (await store.taskAction(id, method)))}
      >
        <Icon name={icon} size={14} />
        {label}
        {key !== undefined && kbd(key)}
      </Button>
    );

  return (
    <div data-focus-group="actions">
      <div className="pane-actions">
        {isClosed(task) ? (
          action('task.reopen', 'Reopen', 'play', undefined, true)
        ) : (
          <>
            {task.active_since === null
              ? action('task.start', `Start #${id}`, 'play', 's')
              : action('task.stop', `Stop #${id}`, 'stop', 's')}
            {action('task.done', 'Done', 'check', 'd', true)}
          </>
        )}
        {offers('task.modify') && (
          <Button
            size="sm"
            disabled={!writable}
            data-focus="edit"
            data-pane-key="e"
            aria-keyshortcuts="e"
            onClick={() => store.editTask(id)}
          >
            <Icon name="edit" size={14} />
            Edit
            {kbd('e')}
          </Button>
        )}
        {items.length > 0 && <MoreActions task={id} items={items} disabled={!writable} />}
      </div>
      {!writable && <p className="pane-paused">Paused while offline · reading still works</p>}
      <Refusal error={error} />
      {ask.key !== null && <CancelAsk task={task} ask={ask} />}
      <p className="pane-said" role="status">
        {ask.said}
      </p>
    </div>
  );
}

export function TaskHeader({ task, more }: { task: TaskDetail; more: MenuItem[] }) {
  return (
    <header className="pane-h">
      <div className="pane-crumbs">
        <span>#{task.short_id}</span>
        {task.project !== null && <span className="pane-project">· {task.project}</span>}
        <span className="pane-grow" />
        <CopyTask task={task} />
      </div>
      <h2 data-focus="title" tabIndex={-1}>
        {task.title}
      </h2>
      <StateChips task={task} />
      <TaskActions task={task} more={more} />
    </header>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** A date as the table spells it, and how far off it is. */
function DateFact({
  label,
  iso,
  now,
  danger = false,
  past = false,
}: {
  label: string;
  iso: string | null;
  now: number;
  danger?: boolean;
  /** A date that is only looked up: how long ago it was says nothing. */
  past?: boolean;
}) {
  if (iso === null) return null;
  const at = Date.parse(iso);
  const { relative, absolute } = relativeTime(iso, now);
  return (
    <Fact label={label}>
      <span className={cx('mono', danger && 'cell-danger')} title={absolute}>
        {Number.isNaN(at) ? iso : calendarDay(at, now)}
      </span>
      {!past && !Number.isNaN(at) && <span className="muted"> · {relative}</span>}
    </Fact>
  );
}

/** The daemon's total already counts the running clock, as it stood when the task was read. */
function Tracked({ task, now }: { task: TaskDetail; now: number }) {
  const [read, setRead] = useState({ task, at: now });
  if (read.task !== task) setRead({ task, at: now });
  const total = durationMs(task.tracked);
  const started = task.active_since === null ? NaN : Date.parse(task.active_since);
  if (Number.isNaN(started) || total === null) return <span className="mono">{formatDuration(task.tracked)}</span>;
  return (
    <span className="mono">
      {elapsed(total + Math.max(0, now - read.at))}
      <span className="muted"> · this run {elapsed(now - started)}</span>
    </span>
  );
}

/** Only what the task has: a date nobody set is left out, not drawn as a dash. */
export function TaskFacts({ task }: { task: TaskDetail }) {
  const { now } = usePaneClock();
  const { offers } = useWrites();
  return (
    <div className="pane-s">
      <dl className="pane-facts">
        {/* D236: only a live claim is answered, so a row here is always one. */}
        {task.claimed_by != null && (
          <Fact label="Claimed">
            {task.claimed_by} until <When iso={task.claim_expires ?? null} />
          </Fact>
        )}
        <Fact label="Project">{task.project ?? <span className="muted">none</span>}</Fact>
        <DateFact label="Due" iso={task.due} now={now} danger={isOverdue(task, now)} />
        <DateFact label="Scheduled" iso={task.scheduled} now={now} />
        <DateFact label="Wait" iso={task.wait} now={now} />
        {task.estimate !== null && (
          <Fact label="Estimate">
            <span className="mono">{formatDuration(task.estimate)}</span>
          </Fact>
        )}
        <Fact label="Tracked">
          <Tracked task={task} now={now} />
        </Fact>
        {(task.tags.length > 0 || offers('tag.add')) && (
          <Fact label="Tags">
            <TaskTags task={task} />
          </Fact>
        )}
        <DateFact label="Created" iso={task.created} now={now} past />
        <Fact label="Modified">
          <When iso={task.modified} />
          <span className="mono muted"> · rev {task._rev}</span>
        </Fact>
      </dl>
    </div>
  );
}
