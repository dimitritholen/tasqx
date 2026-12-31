import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { readAllTasks } from './allTasks';
import { addDays } from './days';
import { isOpen } from './open';
import { eventsOrError } from './panels';
import type { Events } from './panels';

/** The fields every chart needs, and nothing else; `depends_on` is the DAG's. */
const CHART_TASK_FIELDS = [
  'id', 'short_id', 'title', 'status', 'priority', 'project', 'estimate', 'urgency', 'tags', 'due', 'depends_on',
  'created', 'completed', 'tracked', 'active_since',
];
/** What the Charts screen draws, as one set (D328). `events` only where a chart replays them. */
export interface ChartSet {
  /** When the daemon had answered; `tracked` counts a running timer up to about here. */
  at: number;
  tasks: TaskRow[];
  /** The first day `events` are of; another range must not be drawn from them. */
  first: number | null;
  events?: Events | ApiError;
}

/** Every task, and with `first` the events a replay from that day needs. */
export async function loadCharts(client: ApiClient, first: number | null, tasksAlone: boolean): Promise<ChartSet> {
  // Events first and tasks last, for the reason `loadDash` gives.
  const events = first === null ? undefined : await eventsOrError(client, addDays(first, -1), tasksAlone);
  const tasks = await readAllTasks(client, { fields: CHART_TASK_FIELDS });
  return { at: Date.now(), tasks, first, events };
}

/**
 * Open tasks with an estimate and time on them, the furthest along first. The
 * daemon's `tracked` has a running timer in it up to its answer at `at`, so
 * only what ran since is added.
 */
export function trackedAgainstEstimate(tasks: TaskRow[], at: number, now: number): { task: TaskRow; tracked: number; estimate: number }[] {
  return tasks
    .filter((task) => isOpen(task) && task.estimate !== null)
    .map((task) => {
      const running = task.status === 'active' ? Math.max(0, now - at) / 1000 : 0;
      return { task, tracked: seconds(task.tracked) + running, estimate: seconds(task.estimate) };
    })
    .filter(({ tracked, estimate }) => tracked > 0 && estimate > 0)
    .sort((a, b) => b.tracked / b.estimate - a.tracked / a.estimate || a.task.short_id - b.task.short_id);
}

/** An ISO 8601 duration of weeks, days and time, in seconds; 0 for none. */
export function seconds(iso: string | null | undefined): number {
  const m = /^P(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?$/.exec(iso ?? '');
  const [weeks, days, hours, minutes, secs] = [1, 2, 3, 4, 5].map((at) => Number(m?.[at] ?? 0)) as [number, number, number, number, number];
  return (((weeks * 7 + days) * 24 + hours) * 60 + minutes) * 60 + secs;
}
