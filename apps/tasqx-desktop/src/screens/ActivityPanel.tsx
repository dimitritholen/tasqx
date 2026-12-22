import { useMemo, useRef } from 'react';

import { StaleNote } from '../charts/PanelError';
import { activityItems } from '../state/activity';
import { clock } from '../state/due';
import { ACTIVITY_LIMIT, loadActivity } from '../state/panels';
import type { ActivityData } from '../state/panels';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { ActivityRow, useOpenTask } from './ActivityRow';
import { DashPanel } from './DashPanel';
import { useListFocus } from '../ui/useListFocus';

export function Activity({ now }: { now: number }) {
  const { state, store } = useStore();
  // Not there when they were opened: asked for again at every read, whatever number their events have.
  const doubted = useRef(new Set<string>());
  const read = useLiveRead('activity', '', 'activity', (client) => {
    const held = store.reads.get<ActivityData>('activity').data?.tasks;
    // A short id never changes, so a row on the page or the tail before this one names it for good.
    const known = new Map([...(held ?? []), ...store.getState().tasks.data.map((row) => [row.id, row.short_id] as const)]);
    return loadActivity(client, known, doubted.current);
  });
  const { said, open } = useOpenTask((id) => {
    doubted.current.add(id);
    read.retry();
  });
  const projects = useMemo(() => new Map(state.projects.data.map((project) => [project.id, project.name])), [state.projects.data]);
  const { list, ...focus } = useListFocus<HTMLUListElement>();
  const { data: shown, fresh, error } = read;
  const side = shown === undefined || fresh || error !== null ? 'newest first' : `newest first, as of ${clock(shown.at)}`;
  return (
    <DashPanel title="Activity" side={side} read={read} failed="Could not load the activity" skeleton={6}>
      {({ at, events, tasks }) => (
        <>
          <StaleNote error={read.error} at={at} onRetry={read.retry} />
          {events.length === 0 && <p className="panel-none">Nothing yet. Changes to tasks, notes and projects show up here.</p>}
          <p className="activity-said" role="status">
            {said}
          </p>
          <ul className="activity-list" ref={list} {...focus}>
            {activityItems(events, ACTIVITY_LIMIT).map((item) => (
              <ActivityRow key={item.events[0]!.id} item={item} names={{ tasks, projects }} now={now} open={open} />
            ))}
          </ul>
        </>
      )}
    </DashPanel>
  );
}
