import { FakeTransport } from '../test/fakeTransport';
import { ApiClient } from './client';
import { ApiError, parseFrame, type Capabilities, type EventFrame } from './envelope';
import type { Connected } from './transport';

const CAPS: Capabilities = {
  api: '1',
  methods: ['core.capabilities', 'task.list', 'task.get'],
  params: { 'core.capabilities': [], 'task.list': ['status'], 'task.get': ['id'] },
  features: ['events'],
  urgency_full: 12,
  default_project: 'tasqx',
  store: '/tmp/tasks.db',
  store_id: 'client-test-store',
};

function at<T>(items: readonly T[], index: number): T {
  const item = items[index];
  if (item === undefined) throw new Error(`nothing at index ${index}`);
  return item;
}

/** The id of the nth line the client wrote. */
function sentId(t: FakeTransport, index: number): string {
  return String(at(t.sentFrames(), index)['id']);
}

function lastId(t: FakeTransport): string {
  return sentId(t, t.sent.length - 1);
}

function respond(t: FakeTransport, id: string, result: unknown): void {
  t.pushLine(JSON.stringify({ tasqx: '1', id, ok: true, result }));
}

async function connected(caps = CAPS): Promise<{ t: FakeTransport; client: ApiClient }> {
  const t = new FakeTransport();
  const client = new ApiClient(t);
  await client.connect();
  const loading = client.loadCapabilities();
  respond(t, lastId(t), caps);
  await loading;
  return { t, client };
}

describe('parseFrame', () => {
  it('reads a frame with an id as a response', () => {
    const frame = parseFrame('{"tasqx":"1","id":"c1-1","ok":true,"result":{"tasks":[]}}');
    expect(frame).toEqual({
      kind: 'response',
      response: { id: 'c1-1', ok: true, result: { tasks: [] }, step: null },
    });
  });

  it('reads a frame with an event name and no id as an event', () => {
    const frame = parseFrame('{"event":"task.changed","data":{"op":"add","short_id":2}}');
    expect(frame.kind).toBe('event');
  });

  it('reports anything else as malformed with a reason', () => {
    expect(parseFrame('not json').kind).toBe('malformed');
    expect(parseFrame('[]').kind).toBe('malformed');
    expect(parseFrame('{"hello":"world"}')).toEqual({
      kind: 'malformed',
      reason: 'frame is neither a response nor an event',
    });
    expect(parseFrame('{"id":"c1-1"}')).toEqual({
      kind: 'malformed',
      reason: 'response without a boolean ok',
    });
  });
});

describe('ApiClient', () => {
  it('writes the request frame the daemon specifies', async () => {
    const t = new FakeTransport();
    const client = new ApiClient(t);
    await client.connect();
    void client.loadCapabilities();
    expect(at(t.sent, 0)).toBe(
      `{"tasqx":"1","id":"${lastId(t)}","method":"core.capabilities","params":{}}`,
    );
  });

  it('subscribes with a transport-level frame and resolves on the ack', async () => {
    const t = new FakeTransport();
    const client = new ApiClient(t);
    await client.connect();
    await client.subscribe();
    expect(at(t.sent, 0)).toBe(`{"method":"subscribe","id":"${lastId(t)}","params":{"sync":true}}`);
  });

  it('answers the step a call wrote, and null for one that wrote none', async () => {
    const { t, client } = await connected({ ...CAPS, methods: ['task.add'] });
    const [wrote, not] = [client.ask('task.add', {}), client.ask('task.add', {})];
    t.pushLine(JSON.stringify({ tasqx: '1', id: sentId(t, t.sent.length - 2), ok: true, result: { short_id: 1 }, step: 12 }));
    respond(t, lastId(t), { short_id: 2 });
    await expect(wrote).resolves.toMatchObject({ result: { short_id: 1 }, step: 12 });
    await expect(not).resolves.toMatchObject({ result: { short_id: 2 }, step: null });
  });

  it('rejects a subscribe the daemon did not acknowledge', async () => {
    const t = new FakeTransport();
    t.autoAckSubscribe = false;
    const client = new ApiClient(t);
    await client.connect();
    const subscribing = client.subscribe();
    respond(t, lastId(t), { subscribed: false });
    await expect(subscribing).rejects.toMatchObject({ code: 'unavailable' });
  });

  it('gives 50 concurrent requests distinct ids and answers each out of order', async () => {
    const { t, client } = await connected();
    const first = t.sent.length;
    const pending = Array.from({ length: 50 }, (_, i) => client.request<number>('task.get', { id: i }));
    const ids = t
      .sentFrames()
      .slice(first)
      .map((frame) => String(frame['id']));

    expect(ids).toHaveLength(50);
    expect(new Set(ids).size).toBe(50);

    for (let i = 49; i >= 0; i -= 1) respond(t, at(ids, i), i);
    expect(await Promise.all(pending)).toEqual(Array.from({ length: 50 }, (_, i) => i));
  });

  it('never lets an event frame resolve a request', async () => {
    const { t, client } = await connected();
    const events: EventFrame[] = [];
    client.onEvent((event) => events.push(event));

    const pending = client.request<{ tasks: string[] }>('task.list');
    const id = lastId(t);
    let settled = false;
    void pending.then(
      () => (settled = true),
      () => (settled = true),
    );
    t.pushLine(JSON.stringify({ event: 'task.changed', data: { op: 'add', short_id: 2 } }));
    await Promise.resolve();

    expect(settled).toBe(false);
    expect(events).toHaveLength(1);

    respond(t, id, { tasks: ['one'] });
    await expect(pending).resolves.toEqual({ tasks: ['one'] });
  });

  it('drops a response from a previous connection instead of matching it', async () => {
    const { t, client } = await connected();
    const staleId = sentId(t, 0);

    await client.connect();
    const loading = client.loadCapabilities();
    const freshId = lastId(t);
    expect(freshId).not.toBe(staleId);

    t.pushLine(JSON.stringify({ tasqx: '1', id: staleId, ok: true, result: { api: 'stale' } }));
    expect(client.droppedResponses).toBe(1);

    respond(t, freshId, CAPS);
    await expect(loading).resolves.toMatchObject({ api: '1' });
  });

  it('surfaces a server error with its code, message and extra fields intact', async () => {
    const { t, client } = await connected();
    const pending = client.request('task.get', { id: 42 });
    t.pushLine(
      JSON.stringify({
        tasqx: '1',
        id: lastId(t),
        ok: false,
        error: { code: 'not_found', message: 'task 42 does not exist', short_id: 42 },
      }),
    );

    const err: unknown = await pending.catch((e: unknown) => e);
    if (!(err instanceof ApiError)) throw new Error('expected an ApiError');
    expect(err.code).toBe('not_found');
    expect(err.message).toBe('task 42 does not exist');
    expect(err.data).toEqual({ short_id: 42 });
  });

  it('refuses a method core.capabilities did not list', async () => {
    const { client } = await connected();
    expect(client.supports('task.pizza')).toBe(false);
    await expect(client.request('task.pizza')).rejects.toMatchObject({
      code: 'bad_request',
      message: 'desktop client: method "task.pizza" is not in core.capabilities',
    });
  });

  it('refuses a param core.capabilities did not list for that method', async () => {
    const { client } = await connected();
    expect(client.supportsParam('task.list', 'status')).toBe(true);
    expect(client.supportsParam('task.list', 'pizza')).toBe(false);
    await expect(client.request('task.list', { pizza: true })).rejects.toMatchObject({
      code: 'bad_request',
      message: 'desktop client: param "pizza" is not in core.capabilities for method "task.list"',
    });
  });

  it('allows only core.capabilities before capabilities are loaded', async () => {
    const t = new FakeTransport();
    const client = new ApiClient(t);
    await client.connect();

    await expect(client.request('task.list')).rejects.toMatchObject({ code: 'bad_request' });
    const loading = client.loadCapabilities();
    respond(t, lastId(t), CAPS);
    await expect(loading).resolves.toMatchObject({ api: '1' });
  });

  it('a connect that fails after a later one succeeded leaves the later one attached', async () => {
    // Connects settle on cue, out of order: A is rejected after B resolved.
    const t = new FakeTransport();
    const settles: { resolve: () => void; reject: (err: Error) => void }[] = [];
    t.connect = () =>
      new Promise<Connected>((resolve, reject) => {
        settles.push({ resolve: () => resolve({ socket: t.socket, sameUser: true }), reject });
      });
    const client = new ApiClient(t);
    const reasons: string[] = [];
    client.onClose((reason) => reasons.push(reason));

    const a = client.connect();
    const b = client.connect();
    settles[1]?.resolve();
    await b;
    settles[0]?.reject(new Error('No such file or directory (os error 2)'));
    await expect(a).rejects.toThrow('No such file or directory (os error 2)');

    // B's close listener survived A's cleanup.
    t.pushClose('eof');
    expect(reasons).toEqual(['eof']);
  });

  it('rejects every in-flight request with transport_unavailable when the pipe drops', async () => {
    const { t, client } = await connected();
    const first = client.request('task.list');
    const second = client.request('task.get', { id: 1 });

    t.pushClose('eof');

    await expect(first).rejects.toMatchObject({ code: 'transport_unavailable' });
    await expect(second).rejects.toMatchObject({ code: 'transport_unavailable' });
  });

  it('a new connection fails what the old one left unanswered: nothing can answer it now', async () => {
    const { client } = await connected();
    const left = client.request('task.list', { status: 'done' });
    await client.connect();
    // The failure says which request it is of, with its plain values.
    await expect(left).rejects.toMatchObject({ code: 'transport_unavailable', asked: 'task.list status=done' });
  });

  it('rejects the request whose line could not be written', async () => {
    const { t, client } = await connected();
    t.failNextSend = 'transport_unavailable';
    await expect(client.request('task.list')).rejects.toMatchObject({
      code: 'transport_unavailable',
    });
  });

  describe('a request that gets no answer (D328)', () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());
    const outcome = (sent: Promise<unknown>) => {
      const seen = { is: 'waiting' };
      sent.then(() => (seen.is = 'answered'), (err: unknown) => (seen.is = String(err)));
      return seen;
    };

    it('fails at 30 s and says so, while the connection goes on; its late answer is dropped', async () => {
      const { t, client } = await connected();
      const lost = outcome(client.request('task.list'));
      const id = lastId(t);
      await vi.advanceTimersByTimeAsync(29_900);
      expect(lost.is).toBe('waiting');
      await vi.advanceTimersByTimeAsync(200);
      expect(lost.is).toContain('the daemon did not answer in 30 s');
      respond(t, id, { tasks: [] });
      expect(client.droppedResponses).toBe(1);
      const next = outcome(client.request('task.list'));
      respond(t, lastId(t), { tasks: [] });
      await vi.advanceTimersByTimeAsync(0);
      expect(next.is).toBe('answered');
      expect(vi.getTimerCount()).toBe(0);
    });

    it('says of a change that it may already be saved, and of a read that it may still come', async () => {
      const { client } = await connected({ ...CAPS, methods: ['task.get', 'note.list', 'event.steps', 'task.add', 'annotation.move', 'project.use'] });
      const said = ['task.get', 'note.list', 'event.steps', 'task.add', 'annotation.move', 'project.use'].map((method) => outcome(client.request(method)));
      await vi.advanceTimersByTimeAsync(30_000);
      const read = expect.stringMatching(/did not answer in 30 s; it may still be working on it$/);
      const change = expect.stringMatching(/did not answer in 30 s; the change may already be saved, so check before you try again$/);
      expect(said.map(({ is }) => is)).toEqual([read, read, read, change, change, change]);
    });

    it.each([
      ['report.summary', 'it replays the whole store'],
      ['memory.import', 'it reads a folder'],
      ['memory.refresh', 'it reads every file again'],
    ])('gives %s ten minutes: %s', async (method) => {
      const { client } = await connected({ ...CAPS, methods: [...CAPS.methods, method] });
      const report = outcome(client.request(method));
      await vi.advanceTimersByTimeAsync(599_000);
      expect(report.is).toBe('waiting');
      await vi.advanceTimersByTimeAsync(2000);
      expect(report.is).toContain('did not answer in 600 s');
    });
  });
});
