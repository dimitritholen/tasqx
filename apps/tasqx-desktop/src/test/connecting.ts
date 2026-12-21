import type { ApiClient } from '../api/client';
import { ConnectionController } from '../api/connection';
import { FakeTransport } from './fakeTransport';

/** A controller over a transport the test drives, for the tests of the connection's own steps. */

/** Let every pending microtask and every due timer run. */
export async function flush(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

export function deferred(): { promise: Promise<void>; resolve: () => void } {
  let resolve = (): void => {};
  const promise = new Promise<void>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

export function changed(shortId: number): string {
  return JSON.stringify({ event: 'task.changed', data: { op: 'modify', short_id: shortId } });
}

export function retryIn(controller: ConnectionController): number {
  const { nextRetryAt } = controller.getState();
  if (nextRetryAt === null) throw new Error('no retry scheduled');
  return nextRetryAt - Date.now();
}

export function make(loadBaseline?: (client: ApiClient) => Promise<void>): {
  transport: FakeTransport;
  baseline: ReturnType<typeof vi.fn>;
  controller: ConnectionController;
} {
  const transport = new FakeTransport();
  const baseline = vi.fn(loadBaseline ?? (async () => {}));
  const controller = new ConnectionController({ transport, loadBaseline: baseline });
  return { transport, baseline, controller };
}
