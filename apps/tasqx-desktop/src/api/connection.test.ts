import { changed, deferred, flush, make, retryIn } from '../test/connecting';
import { retryDelay, type ConnectionStatus } from './connection';
import { ApiError, type TaskChangedEvent } from './envelope';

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
});

describe('retryDelay', () => {
  it('is the ladder, then the ceiling forever', () => {
    expect([0, 1, 2, 3, 4, 5, 6, 7, 40].map(retryDelay)).toEqual([
      0, 250, 500, 1000, 2000, 4000, 8000, 15000, 15000,
    ]);
  });
});
