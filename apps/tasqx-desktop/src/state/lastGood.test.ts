import { connected } from '../test/connected';
import { baselineScript } from '../test/harness';
import { fails, MEMORY_CAPABILITIES, memoryListRow, taskDetail, taskList, taskRow } from '../test/scripted';
import { loadBaseline, refreshPage } from '../api/baseline';
import { DEFAULT_MEMORY_FILTERS } from './memory';
import { LiveReads } from './liveReads';

/** When each read last succeeded (#127): only an answer that lands sets it, and it is of the question that was asked. */

const at = (time: string) => Date.parse(`2026-09-19T${time}:00.000Z`);

beforeEach(() => void vi.useFakeTimers({ toFake: ['Date'] }));
afterEach(() => void vi.useRealTimers());

describe('the last-good time of a read', () => {
  it('is null before one succeeds, and a failed one sets none', async () => {
    const { store, client } = await connected(baselineScript(taskList([]), { 'project.list': fails('internal', 'disk full') }));
    expect(store.getState().projects.goodAt).toBeNull();
    await loadBaseline(client, store).catch(() => undefined);
    expect(store.getState().projects).toMatchObject({ goodAt: null, error: { code: 'internal' } });
  });

  it('is that of each read, moves with the next good one and stays through a failure', async () => {
    const { store, transport, client } = await connected(baselineScript(taskList([taskRow({ short_id: 1 })])));
    vi.setSystemTime(at('09:00'));
    await loadBaseline(client, store);
    vi.setSystemTime(at('09:05'));
    await refreshPage(client, store);
    expect(store.getState().tasks.goodAt).toBe(at('09:05'));
    expect(store.getState().summary.goodAt).toBe(at('09:00'));

    vi.setSystemTime(at('09:10'));
    transport.script['task.list'] = fails('internal', 'disk full');
    await refreshPage(client, store);
    expect(store.getState().tasks.goodAt).toBe(at('09:05'));
  });

  it('is not moved by a row that is put on the page', async () => {
    const { store, client } = await connected(baselineScript(taskList([taskRow({ short_id: 1 })]), { 'task.get': taskDetail({ short_id: 1 }) }));
    vi.setSystemTime(at('09:00'));
    await loadBaseline(client, store);
    vi.setSystemTime(at('09:05'));
    await store.selectTask(1);
    expect(store.getState().selected.goodAt).toBe(at('09:05'));
    expect(store.getState().tasks.goodAt).toBe(at('09:00'));
  });

  it('belongs to the question: another one that fails leaves the time and the rows of the first', async () => {
    const list = { count: 1, total: 1, next_offset: null, docs: [memoryListRow({ id: 'd1' })] };
    const { store, transport } = await connected({ 'core.capabilities': MEMORY_CAPABILITIES, 'memory.list': list });
    vi.setSystemTime(at('09:00'));
    await store.runMemoryQuery(DEFAULT_MEMORY_FILTERS);
    vi.setSystemTime(at('09:05'));
    transport.script['memory.list'] = fails('internal', 'disk full');
    await store.runMemoryQuery({ ...DEFAULT_MEMORY_FILTERS, project: 'website' });
    const { goodAt, data } = store.getState().memoryResults;
    expect([goodAt, data.filters.project]).toEqual([at('09:00'), null]);
  });

  it('is kept for each slot of the reads a screen makes itself', async () => {
    const reads = new LiveReads();
    expect(reads.get('k').goodAt).toBeNull();
    vi.setSystemTime(at('09:00'));
    await reads.run('k', async () => 1);
    vi.setSystemTime(at('09:05'));
    await reads.run('k', () => Promise.reject(new Error('gone')));
    reads.drop('k');
    expect(reads.get('k')).toMatchObject({ data: 1, goodAt: at('09:00') });
    reads.forget();
    expect(reads.get('k').goodAt).toBeNull();
  });
});
