import { SCRIPTED_CAPABILITIES, ScriptedTransport } from '../test/scripted';
import { ConnectionController } from './connection';
import { maybeSaved, toApiError } from './envelope';

/** A write leaves the app only while the view is live (#127): this is the last gate, behind every control. */

const CAPABILITIES = {
  ...SCRIPTED_CAPABILITIES,
  methods: [...SCRIPTED_CAPABILITIES.methods, 'note.add', 'task.triage_list', 'memory.get', 'memory.import', 'memory.refresh'],
  params: { ...SCRIPTED_CAPABILITIES.params, 'note.add': ['body'], 'task.triage_list': ['limit'], 'memory.get': ['id', 'workdir'], 'memory.import': ['path'], 'memory.refresh': ['id'] },
};

function connection(loadBaseline: (controller: ConnectionController) => Promise<void> = async () => {}) {
  const transport = new ScriptedTransport({ 'core.capabilities': CAPABILITIES, 'note.add': {}, 'task.triage_list': {}, 'memory.get': {} });
  const controller: ConnectionController = new ConnectionController({
    transport,
    heartbeatMs: 0,
    loadBaseline: async (client) => {
      await client.loadCapabilities();
      await loadBaseline(controller);
    },
  });
  return { transport, controller };
}

const refusal = (sent: Promise<unknown>) => sent.then(() => null, toApiError);

it('a write goes out while live, and is refused before it leaves once the connection is stopped', async () => {
  const { transport, controller } = connection();
  await controller.start();
  await controller.client.request('note.add', { body: 'one' });
  const lost: string[] = [];
  controller.client.onLost((_, method) => lost.push(method));
  await controller.stop();
  const error = await refusal(controller.client.request('note.add', { body: 'two' }));
  expect(error).toMatchObject({ code: 'unavailable', message: expect.stringContaining('paused') });
  // It was not sent, so nobody has to check whether it was saved.
  expect(maybeSaved(error)).toBe(false);
  expect(lost).toEqual([]);
  expect(transport.countOf('note.add')).toBe(1);
});

it('while the app catches up a write is refused and a read is not', async () => {
  let error: unknown = null;
  const { transport, controller } = connection(async ({ client }) => {
    error = await refusal(client.request('note.add', { body: 'early' }));
    await client.request('task.triage_list', { limit: 1 });
  });
  await controller.start();
  expect(controller.getState().status).toBe('live');
  expect(error).toMatchObject({ code: 'unavailable' });
  expect(transport.countOf('note.add')).toBe(0);
  expect(transport.countOf('task.triage_list')).toBe(1);
  await controller.stop();
});

it.each([
  ['memory.import', { path: 'C:/notes' }],
  ['memory.refresh', {}],
])('%s changes memory, so it waits as any write; a check for stale references only reads', async (method, params) => {
  let error: unknown = null;
  const { transport, controller } = connection(async ({ client }) => {
    error = await refusal(client.request(method, params));
    await client.request('memory.get', { id: 'd1', workdir: 'C:/site' });
  });
  await controller.start();
  expect(error).toMatchObject({ code: 'unavailable' });
  expect([transport.countOf(method), transport.countOf('memory.get')]).toEqual([0, 1]);
  await controller.stop();
});

it('a dry run changes nothing: it is no write that is out, and one that gets no answer leaves nothing to check', async () => {
  const { transport, controller } = connection();
  transport.script['core.capabilities'] = { ...CAPABILITIES, methods: [...CAPABILITIES.methods, 'task.bulk'], params: { ...CAPABILITIES.params, 'task.bulk': ['dry_run'] } };
  transport.script['task.bulk'] = () => new Promise(() => {});
  await controller.start();
  const { client } = controller;
  const lost: string[] = [];
  client.onLost((_, method) => lost.push(method));
  const tried = refusal(client.request('task.bulk', { dry_run: true }));
  expect(client.writesOut()).toBe(0);
  const written = refusal(client.request('task.bulk', { dry_run: false }));
  expect(client.writesOut()).toBe(1);
  transport.pushClose('gone');
  await Promise.all([tried, written]);
  expect(lost).toEqual(['task.bulk']);
  await controller.stop();
});
