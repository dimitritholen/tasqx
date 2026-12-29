import { connected } from '../test/connected';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';
import { ANNOTATIONS_PAGE } from './annotations';
import { DashboardStore, selectCards, selectRow, type DashboardState } from './store';

function note(id: string): { id: string; body: string; created: string } {
  return { id, body: `note ${id}`, created: '2026-09-18T08:00:00.000Z' };
}

describe('DashboardStore', () => {
  it('hands out immutable snapshots and leaves untouched slices alone', () => {
    const store = new DashboardStore();
    const before: DashboardState = store.getState();

    store.setTasks(taskList([taskRow({ short_id: 1 })]), 0);

    const after = store.getState();
    expect(after).not.toBe(before);
    expect(before.tasks.data).toEqual([]);
    expect(after.projects).toBe(before.projects);
    expect(selectRow(after, 1)?.short_id).toBe(1);
    expect(selectRow(after, 99)).toBeUndefined();
  });

  it('notifies every subscriber and stops when it unsubscribes', () => {
    const store = new DashboardStore();
    const seen: number[] = [];
    const off = store.subscribe(() => seen.push(store.getState().route.page));

    store.setRoute({ page: 1 });
    off();
    store.setRoute({ page: 2 });

    expect(seen).toEqual([1]);
    expect(store.getRoute().page).toBe(2);
  });

  it('selectTask loads the detail and records the selection in the route', async () => {
    const { transport, store } = await connected({
      'task.get': taskDetail({ short_id: 7, title: 'The one' }),
    });

    await store.selectTask(7);

    expect(transport.calls).toEqual([
      { method: 'task.get', params: { ref: 7, annotations_limit: ANNOTATIONS_PAGE } },
    ]);
    expect(store.getState().selected.data?.title).toBe('The one');
    expect(store.getState().selected.loading).toBe(false);
    expect(store.getRoute().sel).toBe(7);

    await store.selectTask(null);
    expect(store.getState().selected.data).toBeNull();
    expect(store.getRoute().sel).toBeNull();
    expect(transport.countOf('task.get')).toBe(1);
  });

  it('keeps a failed selection readable as the error the daemon sent', async () => {
    const { store } = await connected({ 'task.get': fails('not_found', 'no task 404') });

    await store.selectTask(404);

    expect(store.getState().selected.error?.code).toBe('not_found');
    expect(store.getState().selected.error?.message).toBe('no task 404');
  });

  describe('an answer for a task the selection has left (D307)', () => {
    /** `task.get` answers by hand, so a reply can land after the selection moved. */
    async function held() {
      const answers: ((value: unknown) => void)[] = [];
      const it = await connected({ 'task.get': () => new Promise((resolve) => answers.push(resolve)) });
      const answer = async (at: number, value: unknown): Promise<void> => {
        await vi.waitFor(() => expect(answers.length).toBeGreaterThan(at));
        answers[at]!(value);
        await new Promise((resolve) => setTimeout(resolve, 0));
      };
      return { ...it, answer };
    }

    it.each([
      ['its detail', () => taskDetail({ short_id: 1 })],
      ['its refusal', () => fails('not_found', 'no task 1')],
    ])('%s does not replace the task now open', async (_name, late) => {
      const { store, answer } = await held();
      void store.selectTask(1);
      void store.selectTask(2);
      await answer(1, taskDetail({ short_id: 2 }));
      await answer(0, late());
      expect(store.getState().selected.data?.short_id).toBe(2);
      expect(store.getState().selected.error).toBeNull();
    });

    it.each([
      ['its older notes', () => taskDetail({ short_id: 1, annotations: [note('b')] })],
      ['their refusal', () => fails('not_found', 'no task 1')],
    ])('%s do not replace the task now open', async (_name, late) => {
      const { store, answer } = await held();
      void store.selectTask(1);
      await answer(0, taskDetail({ short_id: 1, annotations: [note('a')], annotations_next_offset: 1 }));
      void store.task.loadOlder();
      void store.selectTask(2);
      await answer(2, taskDetail({ short_id: 2 }));
      await answer(1, late());
      expect(store.getState().selected.data?.short_id).toBe(2);
      expect(store.getState().selected.error).toBeNull();
    });

    it('a failed reload of its draft is not reported on the task now open', async () => {
      const { store, answer } = await held();
      void store.selectTask(1);
      await answer(0, taskDetail({ short_id: 1 }));
      store.edits.open(store.getState().selected.data!);
      void store.edits.reload('uuid-1');
      void store.selectTask(2);
      await answer(2, taskDetail({ short_id: 2 }));
      await answer(1, fails('not_found', 'no task 1'));
      expect(store.getState().selected.error).toBeNull();
    });
  });

  it('says so rather than throwing when nothing is connected', async () => {
    const store = new DashboardStore();

    await store.selectTask(1);

    expect(store.getState().selected.error?.code).toBe('transport_unavailable');
  });

  it('"Show older" reaches one page further back, and stops at the last one', async () => {
    const all = Array.from({ length: 45 }, (_, at) => note(`n${String(at).padStart(2, '0')}`));
    const { transport, store } = await connected({
      'task.get': (params: Record<string, unknown>) => {
        const page = all.slice(-Number(params['annotations_limit']));
        return taskDetail({ short_id: 7, annotations: page, annotations_total: 45, annotations_next_offset: page.length < 45 ? page.length : null });
      },
    });
    const limits = () => transport.calls.map((call) => [call.params?.['ref'], call.params?.['annotations_limit']]);
    await store.selectTask(7);
    await store.task.loadOlder();
    expect(store.getState().selected.data?.annotations).toHaveLength(2 * ANNOTATIONS_PAGE);

    // A refresh, and a new annotation with it, keeps the oldest one that was loaded.
    all.push(note('n45'));
    await store.task.refreshById('uuid-7');
    expect(store.getState().selected.data?.annotations[0]?.id).toBe('n00');

    // Nothing left to page: the button's last press must not call again.
    await store.task.loadOlder();
    expect(limits()).toEqual([[7, 20], ['uuid-7', 40], ['uuid-7', 40], ['uuid-7', 60]]);
  });

  it('patches one page row in place and ignores a row that is not on the page', async () => {
    const store = new DashboardStore();
    store.setTasks(taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })]), 0);

    store.patchRow(taskRow({ short_id: 2, title: 'Renamed', _rev: 4 }));
    store.patchRow(taskRow({ short_id: 50, title: 'Elsewhere' }));

    expect(store.getState().tasks.data.map((row) => row.title)).toEqual(['Task 1', 'Renamed']);
  });

  it('selectCards sums the summary the way the cards read it', () => {
    const store = new DashboardStore();
    store.setSummary({
      report: {
        groups: [
          { status: 'pending', count: 5, overdue: 1 },
          { status: 'backlog', count: 2, overdue: 0 },
          { status: 'active', count: 3, overdue: 2 },
          { status: 'triage', count: 4, overdue: 0 },
          { status: 'done', count: 40 },
        ],
        generated: '2026-09-19T09:00:00.000Z',
        filter: '',
        all: false,
        store_empty: false,
      },
      blocked: 6,
      completed: 918,
      working: 5,
      nextMoment: null,
    });

    expect(selectCards(store.getState())).toMatchObject({
      // The running ones are open work too, as every project's count has it (D328).
      open: 10,
      active: 3,
      overdue: 3,
      blocked: 6,
      triage: 4,
      completed: 918,
      working: 5,
    });
  });

  it('reads zeroes off an empty summary rather than throwing', () => {
    expect(selectCards(new DashboardStore().getState())).toEqual({
      open: 0,
      active: 0,
      overdue: 0,
      blocked: 0,
      triage: 0,
      completed: 0,
      working: 0,
    });
  });
});
