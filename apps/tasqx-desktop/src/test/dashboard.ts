import { screen } from '@testing-library/react';

import type { EventRow } from '../api/types';
import { baselineScript } from './harness';
import type { Script } from './scripted';
import { taskList, taskRow } from './scripted';

/** A dashboard with a known set, history and event tail, and how to find its tiles and panels. */

export const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });

/** Now in a test that calls `atNoon`: a fixed local noon, so the hour of the run changes no figure. A second past it, as noon itself is midnight UTC twelve hours from there, which reads as a date without a time. */
export const NOON = new Date(2026, 8, 21, 12, 0, 1).getTime();
export const ago = (days: number) => new Date(NOON - days * 86_400_000).toISOString();

/** Holds the clock at NOON in every test of the block; timers stay real, for the debounces the screens wait on. */
export function atNoon(): void {
  beforeEach(() => void vi.useFakeTimers({ toFake: ['Date'], now: NOON }));
  afterEach(() => void vi.useRealTimers());
}

/** The open tasks the tiles and panels are drawn from. */
export const OPEN_ROWS = [
  taskRow({ short_id: 1, project: 'api', due: ago(3), title: 'Renew the certificate', created: ago(30) }),
  taskRow({ short_id: 2, project: 'api', blocked: true, urgency: 3, title: 'Write the guide', created: ago(30) }),
  taskRow({ short_id: 3, project: 'web', status: 'active', active_since: ago(1), title: 'Ship the page', created: ago(30) }),
];
export const FINISHED = [
  taskRow({ short_id: 8, status: 'done', completed: ago(2), created: ago(30) }),
  taskRow({ short_id: 9, status: 'done', completed: ago(2), created: ago(30) }),
  taskRow({ short_id: 7, status: 'done', completed: ago(9), created: ago(30) }),
];

export const DONE = 'Done, last 7 days';
/** The events that made FINISHED what it is. */
export const HISTORY = FINISHED.map((row, at) => ({ ...event(`h${at}`, 'done', { from: 'pending' }), entity_id: row.id, ts: row.completed!, status_before: 'pending', status_after: 'done' }));

export function event(id: string, op: string, payload: Record<string, unknown> | null): EventRow {
  return { id, entity: 'task', entity_id: `uuid-${id}`, op, payload, ts: '2026-09-19T08:00:00.000Z', actor: null };
}

/** `event.list` answers the panel's tail and the tiles' history apart. */
export const isTail = (params: Record<string, unknown>) => params['limit'] === 20;
export const tail = (events: EventRow[]) => (params: Record<string, unknown>) =>
  isTail(params) ? { count: events.length, events } : { count: HISTORY.length, events: HISTORY };

/** The baseline, with the dashboard's own set answered from the rows above. */
export function panelled(overrides: Script = {}, rows = [...OPEN_ROWS, ...FINISHED]): Script {
  const base = baselineScript(PAGE, { 'event.list': tail([]), ...overrides });
  const list = base['task.list'] as (params: Record<string, unknown>) => unknown;
  return {
    ...base,
    'task.list': (params: Record<string, unknown>) => {
      if (params['limit'] !== 10_000) return list(params);
      return taskList(rows);
    },
  };
}

export function card(name: string): HTMLElement {
  return screen.getByRole('button', { name: new RegExp(`${name}(, trend approximate)?$`) });
}

export const panel = (name: string) => screen.getByRole('region', { name });
