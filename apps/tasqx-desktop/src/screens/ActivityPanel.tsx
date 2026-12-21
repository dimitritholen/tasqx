import { useMemo } from 'react';

import type { EventRow } from '../api/types';
import { StaleNote } from '../charts/PanelError';
import { count as counted } from '../charts/scale';
import { activityItems, activityLine } from '../state/activity';
import type { ActivityItem, Names } from '../state/activity';
import { startOfDay } from '../state/days';
import { clock, elapsed } from '../state/due';
import { ACTIVITY_LIMIT, loadActivity } from '../state/panels';
import type { ActivityData } from '../state/panels';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { Icon } from '../ui/icons';
import { DashPanel } from './DashPanel';

/** `12m`, `3h`, `14:05` earlier today, `2d ago`: short, because the sentence needs the room. */
function when(ts: string, now: number): string {
  const at = Date.parse(ts);
  if (now - at < 3_600_000) return elapsed(now - at);
  return at >= startOfDay(now) ? clock(at) : relativeTime(ts, now).relative;
}

export function Activity({ now }: { now: number }) {
  const { state, store } = useStore();
  const read = useLiveRead('activity', '', 'activity', (client) => {
    const held = store.reads.get<ActivityData>('activity').data?.tasks;
    // A short id never changes, so a row on the page or the tail before this one names it for good.
    return loadActivity(client, new Map([...(held ?? []), ...store.getState().tasks.data.map((row) => [row.id, row.short_id] as const)]));
  });
  const projects = useMemo(() => new Map(state.projects.data.map((project) => [project.id, project.name])), [state.projects.data]);
  const { data: shown, fresh } = read;
  const side = shown === undefined || fresh ? 'newest first' : `newest first, as of ${clock(shown.at)}`;
  return (
    <DashPanel title="Activity" side={side} read={read} asked={`event.list limit=${ACTIVITY_LIMIT}`} failed="Could not load the activity" skeleton={6}>
      {({ at, events, tasks }) => (
        <>
          <StaleNote error={read.error} at={at} onRetry={read.retry} />
          {events.length === 0 && <p className="panel-none">Nothing yet. Changes to tasks, notes and projects show up here.</p>}
          <ul className="activity-list">
            {activityItems(events, ACTIVITY_LIMIT).map((item) => (
              <ActivityRow key={item.events[0]!.id} item={item} names={{ tasks, projects }} now={now} />
            ))}
          </ul>
        </>
      )}
    </DashPanel>
  );
}

const KINDS: Record<string, string> = { task: 'task', project: 'project', note: 'note' };

/** One event as a sentence, or a run of imports as one line that opens on what they were. */
function ActivityRow({ item, names, now }: { item: ActivityItem; names: Names; now: number }) {
  const [event] = item.events as [EventRow, ...EventRow[]];
  const line = activityLine(event, names);
  const many = item.events.length > 1;
  return (
    <li className="activity-item" title={many ? undefined : `${line.text} · ${relativeTime(event.ts, now).absolute}`}>
      <Icon name={line.icon} />
      {many ? (
        <details className="activity-group">
          <summary>
            Imported {item.more && 'at least '}
            {counted(item.events.length, KINDS[event.entity] ?? 'item')}
          </summary>
          <p>{item.events.map((one) => activityLine(one, names).text.replace(/^Imported /, '')).join(', ')}</p>
          {item.more && <p>The panel reads the last {ACTIVITY_LIMIT} changes; the import may go on before them.</p>}
        </details>
      ) : (
        <span className="activity-text">{line.text}</span>
      )}
      <time className="activity-when" dateTime={event.ts}>
        {when(event.ts, now)}
      </time>
    </li>
  );
}
