import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { TauriTransport, type Connected } from './transport';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

const invoked = vi.mocked(invoke);
const listened = vi.mocked(listen);

beforeEach(() => {
  vi.resetAllMocks();
});

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (err: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** Let every queued microtask and resolved await run. */
async function settle(): Promise<void> {
  for (let i = 0; i < 20; i += 1) await Promise.resolve();
}

/**
 * A scripted host: `daemon_reserve` answers 1, 2, 3…, `daemon_connect` answers
 * at once unless `hold` gives it a deferred, and `listen` keeps the handlers
 * so `emit` can play the host's events. `log` is every call, in order.
 */
function scriptHost() {
  const handlers = new Map<string, Set<(event: { payload: unknown }) => void>>();
  const log: string[] = [];
  const unlistened: string[] = [];
  const connects: Deferred<Connected>[] = [];
  let listenGate: Promise<void> | null = null;
  let reserved = 0;
  let held = false;

  listened.mockImplementation(async (event, handler) => {
    log.push(`listen ${String(event)}`);
    if (listenGate !== null) await listenGate;
    const set = handlers.get(String(event)) ?? new Set();
    const h = handler as (e: { payload: unknown }) => void;
    set.add(h);
    handlers.set(String(event), set);
    return () => {
      unlistened.push(String(event));
      set.delete(h);
    };
  });
  invoked.mockImplementation(async (cmd, args) => {
    if (cmd === 'daemon_reserve') {
      reserved += 1;
      log.push(`invoke daemon_reserve -> ${reserved}`);
      return reserved;
    }
    if (cmd === 'daemon_connect') {
      log.push(`invoke daemon_connect ${(args as { attempt: number }).attempt}`);
      if (!held) return { socket: '/tmp/tasqx.sock', sameUser: true };
      const d = deferred<Connected>();
      connects.push(d);
      return d.promise;
    }
    log.push(`invoke ${cmd}`);
    return undefined;
  });

  return {
    log,
    unlistened,
    connects,
    hold: () => {
      held = true;
    },
    gateListen: (gate: Promise<void>) => {
      listenGate = gate;
    },
    emit: (event: string, payload: unknown) => {
      for (const h of handlers.get(event) ?? []) h({ payload });
    },
  };
}

function observe(transport: TauriTransport) {
  const lines: string[] = [];
  const reasons: string[] = [];
  transport.onLine((line) => lines.push(line));
  transport.onClose((reason) => reasons.push(reason));
  return { lines, reasons };
}

describe('TauriTransport', () => {
  it('reserves, then listens, then connects, so no line emitted by the host is lost', async () => {
    const host = scriptHost();
    const transport = new TauriTransport('/tmp/tasqx.sock');
    await expect(transport.connect()).resolves.toEqual({ socket: '/tmp/tasqx.sock', sameUser: true });

    expect(host.log).toEqual([
      'invoke daemon_reserve -> 1',
      'listen tasqx://line',
      'listen tasqx://closed',
      'invoke daemon_connect 1',
    ]);
    expect(invoked).toHaveBeenCalledWith('daemon_connect', { socket: '/tmp/tasqx.sock', attempt: 1 });

    await transport.close();
    expect(host.unlistened).toEqual(['tasqx://line', 'tasqx://closed']);
    expect(host.log.at(-1)).toBe('invoke daemon_disconnect');
  });

  it('delivers host events to the registered callbacks', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const seen = observe(transport);
    await transport.connect();

    host.emit('tasqx://line', { attempt: 1, line: '{"ok":true}' });
    host.emit('tasqx://closed', { attempt: 1, reason: 'eof' });

    expect(seen.lines).toEqual(['{"ok":true}']);
    expect(seen.reasons).toEqual(['eof']);
  });

  it('drops the events of a connection it has replaced', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const seen = observe(transport);
    await transport.connect();
    await transport.connect();

    // The replaced connection's threads can still emit after the new one is up.
    host.emit('tasqx://line', { attempt: 1, line: 'stale' });
    host.emit('tasqx://closed', { attempt: 1, reason: 'stale close' });
    host.emit('tasqx://line', { attempt: 2, line: 'fresh' });

    expect(seen.lines).toEqual(['fresh']);
    expect(seen.reasons).toEqual([]);
  });

  it('runs a second connect only after the first has settled, and its failure never touches the second', async () => {
    const host = scriptHost();
    host.hold();
    const transport = new TauriTransport();
    const seen = observe(transport);

    const a = transport.connect();
    await settle();
    const b = transport.connect();
    await settle();
    // B waits its turn: nothing of it has reached the host while A is open.
    expect(host.log.filter((l) => l.startsWith('invoke daemon_connect'))).toEqual([
      'invoke daemon_connect 1',
    ]);

    host.connects[0]?.reject('No such file or directory (os error 2)');
    await expect(a).rejects.toThrow('No such file or directory (os error 2)');
    await settle();
    host.connects[1]?.resolve({ socket: '/tmp/tasqx.sock', sameUser: true });
    await expect(b).resolves.toEqual({ socket: '/tmp/tasqx.sock', sameUser: true });

    // A's cleanup released only A's listeners; B's still deliver.
    host.emit('tasqx://line', { attempt: 2, line: 'b is live' });
    expect(seen.lines).toEqual(['b is live']);
  });

  it('a setup still listening when Stop comes never connects and releases what it took', async () => {
    const host = scriptHost();
    const gate = deferred<void>();
    host.gateListen(gate.promise);
    const transport = new TauriTransport();
    const seen = observe(transport);

    const connecting = transport.connect();
    await settle();
    const stopped = transport.close();
    gate.resolve();

    await expect(connecting).rejects.toThrow();
    await stopped;
    expect(host.log.some((l) => l.startsWith('invoke daemon_connect'))).toBe(false);
    expect(host.log.at(-1)).toBe('invoke daemon_disconnect');
    expect(host.unlistened.sort()).toEqual(['tasqx://closed', 'tasqx://line']);

    host.emit('tasqx://closed', { attempt: 1, reason: 'late' });
    expect(seen.reasons).toEqual([]);
  });

  it('drops every event once it is closed', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const seen = observe(transport);
    await transport.connect();
    await transport.close();

    host.emit('tasqx://closed', { attempt: 1, reason: 'late' });
    expect(seen.reasons).toEqual([]);
  });

  it('maps the host transport_unavailable string onto the typed error', async () => {
    invoked.mockRejectedValue('transport_unavailable');
    const transport = new TauriTransport();

    await expect(transport.send('{}')).rejects.toMatchObject({
      code: 'transport_unavailable',
      message: 'transport_unavailable',
    });

    invoked.mockRejectedValue('No such file or directory (os error 2)');
    await expect(transport.send('{}')).rejects.toThrow('No such file or directory (os error 2)');
  });

  it('turns the host finding no daemon into a typed error that carries the address (task 100)', async () => {
    const host = scriptHost();
    host.hold();
    const transport = new TauriTransport();

    const connecting = transport.connect();
    await settle();
    host.connects[0]?.reject('daemon_not_running: tasqx-default');
    await expect(connecting).rejects.toMatchObject({
      code: 'daemon_not_running',
      message: 'no tasqx daemon at tasqx-default',
      data: { socket: 'tasqx-default' },
    });
  });
});
