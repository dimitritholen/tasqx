import { changed, deferred, flush, make } from '../test/connecting';
import { applyEvent } from './connection';
import { type EventFrame, type TaskChangedEvent } from './envelope';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('ConnectionController', () => {
  it('reloads the baseline on a gap and records what was dropped', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();

    transport.pushLine(JSON.stringify({ event: 'task.changed.gap', dropped: 3 }));

    expect(controller.getState().status).toBe('synchronizing');
    expect(controller.getState().diagnostic).toBe('gap: 3 dropped');
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState().status).toBe('live');
    expect(controller.resyncReasons).toEqual(['gap: 3 dropped']);
  });

  it('a gap during the baseline starts the baseline over and drops the partial buffer', async () => {
    const gate = deferred();
    let calls = 0;
    const { transport, baseline, controller } = make(async () => {
      calls += 1;
      if (calls === 1) await gate.promise;
    });
    const seen: EventFrame[] = [];
    controller.onEvent((event) => seen.push(event));
    void controller.start();
    await flush();
    expect(controller.getState().status).toBe('synchronizing');

    transport.pushLine(changed(1));
    transport.pushLine(JSON.stringify({ event: 'task.changed.gap', dropped: 2 }));
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState().status).toBe('live');
    // The event buffered before the gap is stale by definition and never replayed.
    expect(seen).toEqual([]);

    gate.resolve();
    await flush();
    expect(controller.getState().status).toBe('live');
    expect(baseline).toHaveBeenCalledTimes(2);
  });

  it('reloads the baseline on a frame it cannot read', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();

    transport.pushLine('{"not":"a frame"}');
    await flush();

    expect(controller.getState().diagnostic).toBe('malformed frame');
    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState().status).toBe('live');
  });

  it('reloads the baseline on an event name it does not know', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();

    transport.pushLine(JSON.stringify({ event: 'task.exploded' }));
    await flush();

    expect(controller.getState().diagnostic).toBe('unknown event task.exploded');
    expect(baseline).toHaveBeenCalledTimes(2);
  });

  it('reloads the baseline when the user asks for a refresh', async () => {
    const { baseline, controller } = make();
    await controller.start();

    controller.resync('manual refresh');
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState()).toMatchObject({ status: 'live', diagnostic: 'manual refresh' });
  });

  it('resynchronizes when an entity revision goes backwards, but not on a repeat', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();
    const push = (rev: number): void =>
      transport.pushLine(
        JSON.stringify({ event: 'task.changed', data: { op: 'modify', short_id: 4, entity_id: 'u4', _rev: rev } }),
      );

    // The daemon stamps each row of one pump with the task's current rev, so
    // a burst for one task repeats a revision and that is not an anomaly.
    push(5);
    push(5);
    push(6);
    await flush();
    expect(baseline).toHaveBeenCalledTimes(1);

    push(3);
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.resyncReasons).toEqual(['non-increasing revision: u4 6 -> 3']);
    expect(controller.getState().status).toBe('live');

    // A fresh baseline starts a fresh stream: the old high-water mark is gone.
    push(3);
    await flush();
    expect(baseline).toHaveBeenCalledTimes(2);
  });

  it('reloads the baseline on an operation it does not know', async () => {
    const { transport, baseline, controller } = make();
    const seen: EventFrame[] = [];
    controller.onEvent((event) => seen.push(event));
    await controller.start();

    transport.pushLine(JSON.stringify({ event: 'task.changed', data: { op: 'teleport', short_id: 3, _rev: 4 } }));
    await flush();

    expect(controller.getState().diagnostic).toBe('unknown operation teleport');
    expect(baseline).toHaveBeenCalledTimes(2);
    expect(seen).toEqual([]);
  });

  it('treats a task.changed without an op as unreadable and reloads the baseline', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();

    transport.pushLine(JSON.stringify({ event: 'task.changed', data: { short_id: 3 } }));
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState().status).toBe('live');
  });

  it.each([
    ['a gap', JSON.stringify({ event: 'task.changed.gap', dropped: 2 })],
    ['a malformed frame', '{"not":"a frame"}'],
    ['an unknown event', JSON.stringify({ event: 'task.exploded' })],
    ['an unknown operation', JSON.stringify({ event: 'task.changed', data: { op: 'teleport', short_id: 3 } })],
    ['a lower revision', JSON.stringify({ event: 'task.changed', data: { op: 'modify', short_id: 4, entity_id: 'u4', _rev: 1 } })],
  ])('after %s, no delta reaches the store until the full baseline is back', async (_name, line) => {
    const gate = deferred();
    let loads = 0;
    const { transport, controller } = make(async () => {
      loads += 1;
      if (loads === 2) await gate.promise;
    });
    const seen: number[] = [];
    controller.onEvent((event) => seen.push(Number((event as TaskChangedEvent).data.short_id)));
    await controller.start();
    transport.pushLine(JSON.stringify({ event: 'task.changed', data: { op: 'modify', short_id: 4, entity_id: 'u4', _rev: 5 } }));
    expect(seen).toEqual([4]);

    transport.pushLine(line);
    await flush();
    expect(controller.getState()).toMatchObject({ status: 'synchronizing', stale: true });
    transport.pushLine(changed(8));
    expect(seen).toEqual([4]);

    gate.resolve();
    await flush();

    expect(loads).toBe(2);
    expect(controller.getState().status).toBe('live');
    expect(seen).toEqual([4, 8]);
  });

  it('keeps only the last 20 resync reasons', async () => {
    const { transport, controller } = make();
    await controller.start();

    for (let i = 0; i < 25; i += 1) {
      transport.pushLine(JSON.stringify({ event: 'task.changed.gap', dropped: i }));
    }
    await flush();

    expect(controller.resyncReasons).toHaveLength(20);
    expect(controller.resyncReasons.at(0)).toBe('gap: 5 dropped');
    expect(controller.resyncReasons.at(-1)).toBe('gap: 24 dropped');
  });
});

describe('applyEvent', () => {
  const event = (op: string, rev?: number): EventFrame => ({
    event: 'task.changed',
    data: rev === undefined ? { op } : { op, _rev: rev },
  });

  it('applies only a strictly newer revision of a field-level change', () => {
    expect(applyEvent({ rev: 4 }, event('update', 5))).toBe('apply');
    expect(applyEvent({}, event('update', 1))).toBe('apply');
    expect(applyEvent({ rev: 4 }, event('update', 4))).toBe('ignore');
    expect(applyEvent({ rev: 4 }, event('update', 3))).toBe('ignore');
    expect(applyEvent({ rev: 4 }, event('update'))).toBe('reload');
  });

  it('reloads for any op that can remove or reshape the entity, however new', () => {
    for (const op of ['done', 'cancel', 'delete', 'remove', 'reopen', 'teleport']) {
      expect(applyEvent({ rev: 1 }, event(op, 99))).toBe('reload');
    }
    expect(applyEvent({ rev: 1 }, { event: 'task.changed.gap', dropped: 2 })).toBe('reload');
  });
});
