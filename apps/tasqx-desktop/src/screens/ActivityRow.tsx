import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';

import { toApiError } from '../api/envelope';
import type { EventRow } from '../api/types';
import { count as counted } from '../charts/scale';
import { usePane } from '../shell/pane';
import { activityLine } from '../state/activity';
import type { ActivityItem, ActivityLine, Names } from '../state/activity';
import { startOfDay } from '../state/days';
import { clock, elapsed } from '../state/due';
import { ACTIVITY_LIMIT } from '../state/panels';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { selectFound } from './route';

type Task = NonNullable<ActivityLine['task']>;
export type OpenActivityTask = (task: Task, link: HTMLElement) => Promise<void>;

/**
 * Opens the task a row names in the pane beside it, by its uuid: the number on
 * the row may be another task's by now (D329), so the daemon is asked
 * for the task at the press, and that very answer is what `show` puts in the pane. `gone` hears of a task that is not there any more.
 */
export function useOpenTask(gone: (id: string) => void, show = selectFound): { said: string; open: OpenActivityTask; cancel: () => void } {
  const { store } = useStore();
  const pane = usePane();
  const [said, say] = useState('');
  const press = useRef(0);
  useEffect(() => () => void (press.current += 1), []);

  async function open({ id, shortId }: Task, link: HTMLElement): Promise<void> {
    const mine = (press.current += 1);
    const { sel } = store.getState().route;
    // Another press, another row or another screen since: this one has nothing to open any more.
    const late = () => mine !== press.current || store.getState().route.sel !== sel;
    say('');
    try {
      const task = await store.task.find(id);
      if (late()) return;
      pane.open(link);
      show(store, task);
    } catch (err) {
      if (late()) return;
      const { code, message } = toApiError(err);
      if (code !== 'not_found') return say(`#${shortId} could not be opened. ${code} ${message}`);
      say('That task was removed.');
      // Its link goes now; the row it was in is still here.
      link.closest<HTMLElement>('[data-row]')?.focus();
      gone(id);
    }
  }
  /** What is still opening is not wanted any more, and what was said of the last one is over. */
  function cancel(): void {
    press.current += 1;
    say('');
  }
  return { said, open, cancel };
}

/** `12m`, `3h`, `14:05` earlier today, `2d ago`: short, because the sentence needs the room. */
function when(ts: string, now: number): string {
  const at = Date.parse(ts);
  if (now - at < 3_600_000) return elapsed(now - at);
  return at >= startOfDay(now) ? clock(at) : relativeTime(ts, now).relative;
}

function TaskLink({ task, open }: { task: Task; open: OpenActivityTask }) {
  return (
    <button type="button" className="activity-task" aria-label={`Open #${task.shortId}`} onClick={(event) => void open(task, event.currentTarget)}>
      #{task.shortId}
    </button>
  );
}

const KINDS: Record<string, string> = { task: 'task', project: 'project', note: 'note' };

/** A run of imports as one line that opens on what they were. */
function Imports({ item, names, open }: { item: ActivityItem; names: Names; open: OpenActivityTask }) {
  const what = (event: EventRow): ReactNode => {
    const { task, text } = activityLine(event, names);
    return task === null ? text.replace(/^Imported /, '') : <TaskLink task={task} open={open} />;
  };
  return (
    <details className="activity-group">
      <summary>
        Imported {item.more && 'at least '}
        {counted(item.events.length, KINDS[item.events[0]!.entity] ?? 'item')}
      </summary>
      <p>
        {item.events.map((event, at) => (
          <span key={event.id}>
            {at > 0 && ', '}
            {what(event)}
          </span>
        ))}
      </p>
      {item.more && <p>The panel reads the last {ACTIVITY_LIMIT} changes; the import may go on before them.</p>}
    </details>
  );
}

/** ` and 4 more tasks`: the others that the same step did the same to. */
function others({ events, more }: ActivityItem): string {
  const count = events.length - 1;
  return count === 0 ? '' : ` and ${more ? 'at least ' : ''}${count} more ${count === 1 && !more ? 'task' : 'tasks'}`;
}

function Sentence({ line, rest, open }: { line: ActivityLine; rest: string; open: OpenActivityTask }) {
  if (line.task === null) return <span className="activity-text">{line.text + rest}</span>;
  return (
    <span className="activity-text">
      {line.before}
      <TaskLink task={line.task} open={open} />
      {line.after}
      {rest}
    </span>
  );
}

/** One event as a sentence, or the same one on several tasks, or a run of imports. */
export function ActivityRow({ item, names, now, open }: { item: ActivityItem; names: Names; now: number; open: OpenActivityTask }) {
  const [event] = item.events as [EventRow, ...EventRow[]];
  const line = activityLine(event, names);
  const rest = others(item);
  const isRun = event.op === 'import' && rest !== '';
  return (
    <li className="activity-item" data-row tabIndex={-1} title={isRun ? undefined : `${line.text}${rest} · ${relativeTime(event.ts, now).absolute}`}>
      <Icon name={line.icon} />
      {isRun ? <Imports item={item} names={names} open={open} /> : <Sentence line={line} rest={rest} open={open} />}
      <time className="activity-when" dateTime={event.ts}>
        {when(event.ts, now)}
      </time>
    </li>
  );
}
