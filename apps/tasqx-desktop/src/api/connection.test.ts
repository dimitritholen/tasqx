import { FakeTransport } from '../test/fakeTransport';
import type { ApiClient } from './client';
import {
  ConnectionController,
  applyEvent,
  retryDelay,
  type ConnectionStatus,
} from './connection';
import { ApiError, type EventFrame, type TaskChangedEvent } from './envelope';

/** Let every pending microtask and every due timer run. */
async function flush(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

function deferred(): { promise: Promise<void>; resolve: () => void } {
  let resolve = (): void => {};
  const promise = new Promise<void>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function changed(shortId: number): string {
  return JSON.stringify({ event: 'task.changed', data: { op: 'modify', short_id: shortId } });
}

function retryIn(controller: ConnectionController): number {
  const { nextRetryAt } = controller.getState();
  if (nextRetryAt === null) throw new Error('no retry scheduled');
  return nextRetryAt - Date.now();
}

function make(loadBaseline?: (client: ApiClient) => Promise<void>): {
  transport: FakeTransport;
  baseline: ReturnType<typeof vi.fn>;
  controller: ConnectionController;
} {
  const transport = new FakeTransport();
  const baseline = vi.fn(loadBaseline ?? (async () => {}));
  const controller = new ConnectionController({ transport, loadBaseline: baseline });
  return { transport, baseline, controller };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('ConnectionController', () => {
  it('walks disconnected, connecting, synchronizing, live in that order', async () => {
    const { controller } = make();
    const statuses: ConnectionStatus[] = [];
    controller.subscribe(() => {
      const { status } = controller.getState();
      if (statuses.at(-1) !== status) statuses.push(status);
    });

    await controller.start();

    expect(statuses).toEqual(['disconnected', 'connecting', 'synchronizing', 'live']);
    expect(controller.getState()).toMatchObject({
      stale: false,
      socket: '/tmp/tasqx-fake.sock',
      attempt: 0,
      nextRetryAt: null,
      offline: false,
    });
  });

  it('buffers events while synchronizing and replays them in order once live', async () => {
    const gate = deferred();
    const { transport, controller } = make(() => gate.promise);
    const seen: number[] = [];
    controller.onEvent((event) => seen.push(Number((event as TaskChangedEvent).data.short_id)));

    const started = controller.start();
    await flush();
    expect(controller.getState().status).toBe('synchronizing');

    transport.pushLine(changed(1));
    transport.pushLine(changed(2));
    expect(seen).toEqual([]);

    gate.resolve();
    await started;

    expect(seen).toEqual([1, 2]);
    expect(controller.getState().status).toBe('live');

    transport.pushLine(changed(3));
    expect(seen).toEqual([1, 2, 3]);
  });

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

  it('reconnects through the ladder when the transport drops', async () => {
    const { transport, baseline, controller } = make();
    await controller.start();

    transport.pushClose('eof');

    expect(controller.getState()).toMatchObject({
      status: 'disconnected',
      stale: true,
      diagnostic: 'transport closed: eof',
      attempt: 1,
    });
    expect(retryIn(controller)).toBe(0);

    await vi.advanceTimersByTimeAsync(0);

    expect(transport.connects).toBe(2);
    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState().status).toBe('live');
  });

  it('retries on exactly the documented ladder and resets after a success', async () => {
    const { transport, controller } = make();
    transport.failConnect = 'no daemon';
    const expected = [0, 250, 500, 1000, 2000, 4000, 8000, 15000, 15000, 15000];

    await controller.start();
    const delays = [retryIn(controller)];
    for (let i = 0; i < expected.length - 1; i += 1) {
      await vi.advanceTimersByTimeAsync(expected[i] ?? 0);
      delays.push(retryIn(controller));
    }

    expect(delays).toEqual(expected);
    expect(controller.getState().attempt).toBe(10);

    transport.failConnect = null;
    await vi.advanceTimersByTimeAsync(15000);

    expect(controller.getState()).toMatchObject({
      status: 'live',
      attempt: 0,
      nextRetryAt: null,
      stale: false,
    });
  });

  it('stops retrying until start is called again', async () => {
    const { transport, controller } = make();
    transport.failConnect = 'no daemon';
    await controller.start();
    const attempts = transport.connects;

    await controller.stop();
    await vi.advanceTimersByTimeAsync(60_000);

    // When the daemon was last heard, not a minute later.
    expect(controller.getState().offlineSince).toBeLessThanOrEqual(Date.now() - 60_000);
    expect(transport.connects).toBe(attempts);
    expect(controller.getState()).toMatchObject({
      status: 'disconnected',
      stopped: true,
      nextRetryAt: null,
    });
    expect(transport.closes).toBe(1);

    transport.failConnect = null;
    await controller.start();
    expect(controller.getState().status).toBe('live');
  });

  it('names the address when the host finds no daemon there, and forgets it once live (task 100)', async () => {
    const { transport, controller } = make();
    transport.failConnectWith = new ApiError('daemon_not_running', 'no tasqx daemon at tasqx-default', {
      socket: 'tasqx-default',
    });

    await controller.start();
    expect(controller.getState()).toMatchObject({
      noDaemonAt: 'tasqx-default',
      diagnostic: 'connect failed: no tasqx daemon at tasqx-default',
    });

    transport.failConnectWith = new Error('Access is denied. (os error 5)');
    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getState().noDaemonAt).toBeNull();

    transport.failConnectWith = null;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(controller.getState()).toMatchObject({ status: 'live', noDaemonAt: null });
  });

  it('forgets the missing daemon as soon as a connect opens, before the baseline settles (task 100)', async () => {
    const gate = deferred();
    const { transport, controller } = make(() => gate.promise);
    transport.failConnectWith = new ApiError('daemon_not_running', 'no tasqx daemon at tasqx-default', {
      socket: 'tasqx-default',
    });
    await controller.start();
    expect(controller.getState().noDaemonAt).toBe('tasqx-default');

    transport.failConnectWith = null;
    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getState()).toMatchObject({ status: 'synchronizing', noDaemonAt: null });
    gate.resolve();
  });

  it('never reads a missing daemon into a failure after the connect opened (task 100)', async () => {
    const { controller } = make(async () => {
      throw new ApiError('daemon_not_running', 'no tasqx daemon at elsewhere', { socket: 'elsewhere' });
    });
    await controller.start();
    expect(controller.getState().noDaemonAt).toBeNull();
  });

  it('reports offline after a second without a live connection and clears it on live', async () => {
    const { transport, controller } = make();
    transport.failConnect = 'no daemon';

    await controller.start();
    expect(controller.getState().offline).toBe(false);

    // Since it went, not since the banner came.
    await vi.advanceTimersByTimeAsync(1000);
    expect(controller.getState()).toMatchObject({ offline: true, offlineSince: Date.now() - 1000 });

    transport.failConnect = null;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(controller.getState()).toMatchObject({ offline: false, offlineSince: null });
  });

  it('goes offline within a heartbeat when the daemon answers that it is shutting down', async () => {
    const { transport, controller } = make();
    await controller.start();
    expect(controller.getState().status).toBe('live');

    await vi.advanceTimersByTimeAsync(1000);
    const frame = transport.sentFrames().at(-1) as { id: string; method: string };
    expect(frame.method).toBe('core.capabilities');
    transport.failConnect = 'daemon is draining';
    transport.pushLine(
      JSON.stringify({
        tasqx: '1',
        id: frame.id,
        ok: false,
        error: { code: 'unavailable', message: 'daemon is shutting down; the request was not applied' },
      }),
    );
    await vi.advanceTimersByTimeAsync(0);

    expect(controller.getState()).toMatchObject({ status: 'disconnected', offline: true });
  });

  it('stays live while the heartbeat is answered', async () => {
    const { transport, controller } = make();
    await controller.start();
    for (let beat = 0; beat < 3; beat += 1) {
      await vi.advanceTimersByTimeAsync(1000);
      const frame = transport.sentFrames().at(-1) as { id: string };
      transport.pushLine(JSON.stringify({ tasqx: '1', id: frame.id, ok: true, result: {} }));
    }
    expect(controller.getState()).toMatchObject({ status: 'live', offline: false });
  });

  it('retries on demand without losing its place in the ladder', async () => {
    const { transport, controller } = make();
    transport.failConnect = 'no daemon';
    await controller.start();
    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getState().attempt).toBe(2);
    const connects = transport.connects;

    await controller.retryNow();

    // One extra connect: the pending retry was cancelled, not run as well.
    expect(transport.connects).toBe(connects + 1);
    expect(controller.getState().attempt).toBe(3);
    expect(retryIn(controller)).toBe(500);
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

  it('recovers events missed across a daemon restart with the full baseline before deltas resume', async () => {
    const gate = deferred();
    let loads = 0;
    const { transport, baseline, controller } = make(async () => {
      loads += 1;
      if (loads === 2) await gate.promise;
    });
    const seen: number[] = [];
    controller.onEvent((event) => seen.push(Number((event as TaskChangedEvent).data.short_id)));
    await controller.start();

    // The daemon goes away; whatever it wrote meanwhile never reaches us.
    transport.pushClose('daemon restarted');
    expect(controller.getState()).toMatchObject({ status: 'disconnected', stale: true });

    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getState()).toMatchObject({ status: 'synchronizing', stale: true });
    expect(transport.connects).toBe(2);

    // A delta that lands during the second baseline waits for it.
    transport.pushLine(changed(7));
    expect(seen).toEqual([]);

    gate.resolve();
    await flush();

    expect(baseline).toHaveBeenCalledTimes(2);
    expect(controller.getState()).toMatchObject({ status: 'live', stale: false });
    expect(seen).toEqual([7]);
  });

  it('keeps climbing the ladder while connects succeed but the baseline does not', async () => {
    const { controller } = make(async () => {
      throw new Error('task.list failed');
    });

    await controller.start();
    const delays = [retryIn(controller)];
    for (const step of [0, 250, 500]) {
      await vi.advanceTimersByTimeAsync(step);
      delays.push(retryIn(controller));
    }

    // A good connect is not a good snapshot: the ladder does not reset.
    expect(delays).toEqual([0, 250, 500, 1000]);
    expect(controller.getState().diagnostic).toBe('connect failed: task.list failed');
  });

  it('marks the data stale while connecting and synchronizing, and only live clears it', async () => {
    const gate = deferred();
    const { controller } = make(() => gate.promise);
    const seen: string[] = [];
    controller.subscribe(() => {
      const { status, stale } = controller.getState();
      const entry = `${status}:${stale}`;
      if (seen.at(-1) !== entry) seen.push(entry);
    });

    const started = controller.start();
    await flush();
    expect(controller.getState()).toMatchObject({ status: 'synchronizing', stale: true });
    gate.resolve();
    await started;

    expect(seen).toEqual(['disconnected:true', 'connecting:true', 'synchronizing:true', 'live:false']);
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

describe('retryDelay', () => {
  it('is the ladder, then the ceiling forever', () => {
    expect([0, 1, 2, 3, 4, 5, 6, 7, 40].map(retryDelay)).toEqual([
      0, 250, 500, 1000, 2000, 4000, 8000, 15000, 15000,
    ]);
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
