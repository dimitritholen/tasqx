import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { TauriTransport } from './transport';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

const invoked = vi.mocked(invoke);
const listened = vi.mocked(listen);

beforeEach(() => {
  vi.resetAllMocks();
});

describe('TauriTransport', () => {
  it('listens before it connects, so no line emitted by the host is lost', async () => {
    const order: string[] = [];
    const unlisten = vi.fn();
    listened.mockImplementation(async (event) => {
      order.push(`listen ${String(event)}`);
      return unlisten;
    });
    invoked.mockImplementation(async (cmd) => {
      order.push(`invoke ${cmd}`);
      return { socket: '/tmp/tasqx.sock' };
    });

    const transport = new TauriTransport('/tmp/tasqx.sock');
    await expect(transport.connect()).resolves.toEqual({ socket: '/tmp/tasqx.sock' });

    expect(order).toEqual(['listen tasqx://line', 'listen tasqx://closed', 'invoke daemon_connect']);
    expect(invoked).toHaveBeenCalledWith('daemon_connect', {
      socket: '/tmp/tasqx.sock',
      attempt: expect.any(String),
    });

    await transport.close();
    expect(unlisten).toHaveBeenCalledTimes(2);
    expect(invoked).toHaveBeenCalledWith('daemon_disconnect');
  });

  /** Capture the host event handlers, and the attempt each connect names. */
  function scriptHost(): {
    emit: (event: string, payload: unknown) => void;
    attempts: string[];
  } {
    const handlers = new Map<string, Set<(event: { payload: unknown }) => void>>();
    listened.mockImplementation(async (event, handler) => {
      const set = handlers.get(String(event)) ?? new Set();
      const h = handler as (e: { payload: unknown }) => void;
      set.add(h);
      handlers.set(String(event), set);
      return () => set.delete(h);
    });
    const attempts: string[] = [];
    invoked.mockImplementation(async (cmd, args) => {
      if (cmd === 'daemon_connect') attempts.push((args as { attempt: string }).attempt);
      return { socket: '/tmp/tasqx.sock' };
    });
    return {
      emit: (event, payload) => {
        for (const h of handlers.get(event) ?? []) h({ payload });
      },
      attempts,
    };
  }

  it('delivers host events to the registered callbacks', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const lines: string[] = [];
    const reasons: string[] = [];
    transport.onLine((line) => lines.push(line));
    transport.onClose((reason) => reasons.push(reason));
    await transport.connect();
    const attempt = host.attempts[0];

    host.emit('tasqx://line', { attempt, line: '{"ok":true}' });
    host.emit('tasqx://closed', { attempt, reason: 'eof' });

    expect(lines).toEqual(['{"ok":true}']);
    expect(reasons).toEqual(['eof']);
  });

  it('drops the events of a connection it has replaced', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const lines: string[] = [];
    const reasons: string[] = [];
    transport.onLine((line) => lines.push(line));
    transport.onClose((reason) => reasons.push(reason));

    await transport.connect();
    await transport.connect();
    const [first, second] = host.attempts;
    expect(first).not.toEqual(second);

    // The replaced connection's threads can still emit after the new one is up.
    host.emit('tasqx://line', { attempt: first, line: 'stale' });
    host.emit('tasqx://closed', { attempt: first, reason: 'stale close' });
    host.emit('tasqx://line', { attempt: second, line: 'fresh' });

    expect(lines).toEqual(['fresh']);
    expect(reasons).toEqual([]);
  });

  it('drops every event once it is closed', async () => {
    const host = scriptHost();
    const transport = new TauriTransport();
    const reasons: string[] = [];
    transport.onClose((reason) => reasons.push(reason));
    await transport.connect();
    const attempt = host.attempts[0];
    await transport.close();

    host.emit('tasqx://closed', { attempt, reason: 'late' });
    expect(reasons).toEqual([]);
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
});
