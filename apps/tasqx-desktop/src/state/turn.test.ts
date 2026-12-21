import { COUNTS, live, PAGE, reads } from '../test/attached';
import { taskList, taskRow } from '../test/scripted';
import { addDays, startOfDay } from './days';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('time passes without an event (D328)', () => {
  const ahead = (due: string[], completed: string[] = []) => (params: Record<string, unknown>) => {
    const filter = String(params['filter']);
    if (filter.startsWith('due.after:now')) return taskList(due.map((iso) => taskRow({ short_id: 1, due: iso })));
    if (filter.startsWith('completed.after:now')) {
      // The daemon's own page: two here, whatever they are.
      const before = /completed\.before:(\S+)/.exec(filter)?.[1] ?? '9';
      const rows = completed.filter((iso) => iso < before).map((iso) => taskRow({ short_id: 1, status: 'done', completed: iso }));
      return taskList(rows.slice(0, 2), { total: rows.length, next_offset: rows.length > 2 ? 2 : null });
    }
    return taskList(PAGE, { total: 2 });
  };
  const start = new Date(2026, 11, 21, 12, 0).getTime();
  const inMinutes = (n: number) => new Date(start + n * 60_000).toISOString();

  it.each([
    ['deadline passes', ahead([inMinutes(10)], [inMinutes(30)])],
    ['completion dated ahead comes', ahead([inMinutes(20)], [inMinutes(30), inMinutes(10)])],
    ['completion of many comes, on whatever page it is', ahead([], [40, 30, 20, 25, 10, 15].map(inMinutes))],
  ])('re-reads the counts, the page and the charts as the next %s, and not before', async (_, list) => {
    vi.setSystemTime(start);
    const { transport, store, detach } = await live({ 'task.list': list });
    const redrawn = vi.fn();
    store.reads.watch('charts', redrawn);

    await vi.advanceTimersByTimeAsync(599_000);
    expect(reads(transport)).toEqual([]);
    await vi.advanceTimersByTimeAsync(2000);
    expect(reads(transport)).toEqual(expect.arrayContaining(['page', ...COUNTS]));
    expect(redrawn).toHaveBeenCalledTimes(1);
    detach();
  });

  // The two ends are one moment in UTC, where CI runs, so the zones are set here: only elsewhere is each seen alone.
  describe.each(['UTC', 'America/Los_Angeles', 'Asia/Kolkata'])('in %s', (zone) => {
    const own = process.env['TZ'];
    beforeEach(() => {
      process.env['TZ'] = zone;
    });
    afterEach(() => {
      if (own === undefined) delete process.env['TZ'];
      else process.env['TZ'] = own;
    });

    it.each([
      ['here', (noon: number) => addDays(startOfDay(noon), 1)],
      ['in UTC', (noon: number) => new Date(noon).setUTCHours(24, 0, 0, 0)],
    ])('re-reads when the day ends %s: then a date is late and the seven days move', async (_, endOfDay) => {
      const end = endOfDay(new Date(2026, 11, 21, 12, 0).getTime());
      vi.setSystemTime(end - 2000);
      const { transport, detach } = await live({ 'task.list': ahead([]) }, { heartbeatMs: 0 });
      await vi.advanceTimersByTimeAsync(1999);
      expect(reads(transport)).toEqual([]);
      await vi.advanceTimersByTimeAsync(1000);
      expect(reads(transport).filter((read) => read === 'report.summary')).toHaveLength(1);
      detach();
      transport.clearCalls();
      await vi.advanceTimersByTimeAsync(2 * 86_400_000);
      expect(reads(transport)).toEqual([]);
    });
  });
});
