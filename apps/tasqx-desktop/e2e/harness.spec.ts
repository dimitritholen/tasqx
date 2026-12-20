import { existsSync } from 'node:fs';
import { get, type ClientRequest } from 'node:http';

import { ScratchApp, expect, test } from './harness';

/** The harness itself: a spec file's world must go away, whatever is still open. */

test('teardown finishes and removes the store while an event stream is still open', async () => {
  const app = await ScratchApp.start();
  // The bridge's SSE response never ends on its own; an HTTP close that waits
  // for it would never return, and the daemon would never be disposed.
  let stream: ClientRequest | null = null;
  await new Promise<void>((done, fail) => {
    stream = get(new URL('__tasqx/events', app.url), (res) => {
      res.resume();
      done();
    });
    stream.on('error', fail);
  });

  const started = Date.now();
  await app.dispose();
  expect(Date.now() - started).toBeLessThan(10_000);
  expect(app.daemon.running).toBe(false);
  expect(existsSync(app.daemon.scratch)).toBe(false);
  (stream as ClientRequest | null)?.destroy();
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
