import { existsSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
import { get, type ClientRequest, type IncomingMessage } from 'node:http';

import { ScratchApp, expect, test } from './harness';

/** The harness itself: a spec file's world must go away, whatever is still open. */

test('teardown finishes and removes the store while an event stream is still open', async () => {
  const app = await ScratchApp.start();
  let stream: ClientRequest | null = null;
  try {
    // A real bridge stream: with a session it is a 200 event stream bound to
    // a daemon connection, which never ends on its own.
    const res = await new Promise<IncomingMessage>((done, fail) => {
      stream = get(new URL(`__tasqx/events?session=${randomUUID()}`, app.url), done);
      stream.on('error', fail);
    });
    res.resume();
    expect(res.statusCode).toBe(200);
    expect(res.headers['content-type']).toBe('text/event-stream');
    expect(res.complete).toBe(false);

    const started = Date.now();
    await app.dispose();
    expect(Date.now() - started).toBeLessThan(10_000);
    expect(app.daemon.running).toBe(false);
    expect(existsSync(app.daemon.scratch)).toBe(false);
  } finally {
    (stream as ClientRequest | null)?.destroy();
    // Idempotent: a no-op after a dispose that ran, the cleanup after one that did not.
    await app.dispose().catch(() => undefined);
  }
});

test('a preview that never finishes closing still lets the daemon and its store go', async () => {
  const app = await ScratchApp.start();
  // Stand-in for a close that stalls on a connection nothing ends.
  const server = (app as unknown as { server: { httpServer: { close: (done?: () => void) => void } } }).server;
  const close = server.httpServer.close.bind(server.httpServer);
  server.httpServer.close = () => undefined;

  const started = Date.now();
  // The stall is still reported, after the rest of teardown has run.
  await expect(app.dispose()).rejects.toThrow('scratch app teardown failed');
  expect(Date.now() - started).toBeLessThan(15_000);
  expect(app.daemon.running).toBe(false);
  expect(existsSync(app.daemon.scratch)).toBe(false);
  close();
});
