import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';

import type { TaskDetail } from '../api/types';
import { calendarDay, clock, elapsed } from '../state/due';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button, cx, IconButton } from '../ui/primitives';
import { useCopy } from './PaneField';
import { Refusal, useDisclosure, useWrite, useWrites } from './paneWrites';
import { isClosed } from './TaskCancel';
import { usePaneClock } from './TaskFacts';
import { isOverdue, UrgencyMeter } from './TaskTable';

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

/** Edit, the timer and the lifecycle, each shown only if the daemon publishes it. */
function TaskActions({ task, more: items }: { task: TaskDetail; more: MenuItem[] }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { busy, error } = useWrite(task.id, 'actions');
  const id = task.short_id;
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
        onClick={() => void store.task.press(task.id, method)}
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
            onClick={() => store.task.edit(task)}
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
    </div>
  );
}

/** The title. Longer than its four lines it scrolls, and is then a stop for the keyboard to do so. */
function Title({ text }: { text: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  const [scrolls, setScrolls] = useState(false);
  useLayoutEffect(() => {
    const el = heading.current;
    if (el === null) return;
    const measure = () => setScrolls(el.scrollHeight > el.clientHeight + 1);
    measure();
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  }, [text]);
  return (
    <h2 ref={heading} data-focus="title" tabIndex={scrolls ? 0 : -1}>
      {text}
    </h2>
  );
}

export function TaskHeader({ task, more }: { task: TaskDetail; more: MenuItem[] }) {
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
      <TaskActions task={task} more={more} />
    </header>
  );
}
