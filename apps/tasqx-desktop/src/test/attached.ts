import { loadBaseline, PAGE_SIZE } from '../api/baseline';
import { ConnectionController, type ConnectionDeps } from '../api/connection';
import type { TaskDetail } from '../api/types';
import { attachEvents } from '../state/events';
import { DashboardStore } from '../state/store';
import { fails, project, ScriptedTransport, taskDetail, taskList, taskRow, type Script } from './scripted';

/** A live store that follows the daemon's events, and what it read since: for the tests of what an event or the clock re-reads. */

export const SUMMARY = {
  groups: [{ status: 'pending', count: 2, overdue: 0 }],
  generated: '2026-09-19T09:00:00.000Z',
  filter: '',
  all: false,
  store_empty: false,
};

/** Two rows on the page, both at _rev 5, so the revision rule has something to compare. */
export const PAGE = [taskRow({ short_id: 1, _rev: 5 }), taskRow({ short_id: 2, _rev: 5 })];

function script(extra: Script = {}): Script {
  return {
    'project.list': { count: 1, store_empty: false, projects: [project('tasqx')] },
    'task.list': (params: Record<string, unknown>) =>
      params['filter'] === '@blocked' || params['filter'] === 'status:done'
        ? taskList([])
        : taskList(PAGE, { total: 2 }),
    'report.summary': SUMMARY,
    'task.get': (params: Record<string, unknown>) =>
      taskDetail({ short_id: Number(String(params['ref']).replace('uuid-', '')), title: 'Refetched', _rev: 9 }),
    ...extra,
  };
}

/** `heartbeatMs: 0` is for a test that crosses days: the probe, twice a second, is all such a test would spend its time on. */
export async function live(extra: Script = {}, deps: Pick<ConnectionDeps, 'heartbeatMs'> = {}): Promise<{
  transport: ScriptedTransport;
  store: DashboardStore;
  controller: ConnectionController;
  detach: () => void;
}> {
  const transport = new ScriptedTransport(script(extra));
  const store = new DashboardStore();
  const controller = new ConnectionController({
    ...deps,
    transport,
    loadBaseline: (client) => loadBaseline(client, store),
  });
  const detach = attachEvents(controller, store);
  await controller.start();
  expect(controller.getState().status).toBe('live');
  transport.clearCalls();
  return { transport, store, controller, detach };
}

/** Select a task the daemon answers as `detail`; its next answer is the script's again. */
export async function opened({ transport, store }: { transport: ScriptedTransport; store: DashboardStore }, detail: TaskDetail): Promise<void> {
  const next = transport.script['task.get'];
  transport.script['task.get'] = detail;
  await store.selectTask(detail.short_id);
  transport.script['task.get'] = next;
}

/** Let the handler's own promises settle; events are delivered synchronously. */
export async function settle(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

/** What was read, by what it was read for; the heartbeat may speak in between. */
export function reads(transport: ScriptedTransport): string[] {
  return transport.calls
    .filter((call) => call.method !== 'core.capabilities')
    .map((call) =>
      call.method !== 'task.list' ? call.method : call.params['limit'] === PAGE_SIZE ? 'page' : `total ${String(call.params['filter']).replace(/^completed.*/, 'completed')}`,
    );
}
const NEXT_DUE = 'due.after:now (status:pending or status:active or status:backlog)';
export const COUNTS = [`total ${NEXT_DUE}`, 'total completed', 'report.summary', 'total @blocked', 'total completed', 'total @working'];

/** A daemon with state: `task.list` leaves out what is not open, `task.get` what does not exist. */
export function daemon(rows: TaskDetail[]): { tasks: Map<number, TaskDetail>; script: Script } {
  const tasks = new Map(rows.map((row) => [row.short_id, row]));
  const open = () => [...tasks.values()].filter((row) => row.status !== 'done');
  return {
    tasks,
    script: {
      'task.list': (params: Record<string, unknown>) =>
        params['filter'] === 'completed.after:now'
          ? taskList([])
          : params['filter'] === '@blocked'
          ? taskList(open().filter((row) => row.blocked))
          : String(params['filter']).startsWith('completed.after:')
            ? taskList([...tasks.values()].filter((row) => row.status === 'done'))
            : taskList(open()),
      'task.get': (params: Record<string, unknown>) =>
        tasks.get(Number(String(params['ref']).replace('uuid-', ''))) ?? fails('not_found', `no task with short id ${String(params['ref'])}`),
    },
  };
}
