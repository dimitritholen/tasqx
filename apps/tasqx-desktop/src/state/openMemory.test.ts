import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import { graphNode, graphResult, memoryDoc, taskDetail } from '../test/scripted';
import { DashboardStore } from './store';

const NO_LINKS = { count: 0, total: 0, next_offset: null, links: [] };
const GONE = new ApiError('not_found', 'not there');
const doc = (title: string) => memoryDoc({ id: 'd1', title });

/** What is open in Memory, with every read but the links answered by the test, in any order. */
function opened() {
  const store = new DashboardStore();
  const asks: { method: string; params: Record<string, unknown>; answer: (result: unknown) => Promise<void> }[] = [];
  const client: ApiClient = {
    supports: () => true,
    onLost: () => () => undefined,
    ask: async (method: string, params: Record<string, unknown>) => ({ result: await client.request(method, params), step: null }),
    request: (method: string, params: Record<string, unknown>) =>
      method === 'link.list'
        ? Promise.resolve(NO_LINKS)
        : new Promise((resolve, reject) =>
            asks.push({
              method,
              params,
              answer: async (result) => {
                if (result instanceof ApiError) reject(result);
                else resolve(result);
                await new Promise((settled) => setTimeout(settled, 0));
              },
            }),
          ),
  } as unknown as ApiClient;
  store.attach(client);
  return { store, asks, detail: () => store.getState().memoryDetail };
}

async function shown() {
  const it = opened();
  void it.store.selectMemoryDoc('d1');
  await it.asks[0]!.answer(doc('First'));
  return it;
}

describe('the document open in Memory', () => {
  it('is not put back by an answer older than what is shown', async () => {
    const { store, asks, detail } = await shown();
    void store.openMemory.refresh();
    void store.openMemory.refresh();
    await asks[2]!.answer(doc('Third'));
    await asks[1]!.answer(doc('Second'));
    expect(detail().data.doc?.title).toBe('Third');
  });

  it('is gone when it was removed during its first read, whichever answer comes first', async () => {
    for (const order of [[0, 1], [1, 0]]) {
      const { store, asks, detail } = opened();
      void store.selectMemoryDoc('d1');
      void store.openMemory.refresh();
      for (const at of order) await asks[at]!.answer(at === 0 ? doc('First') : GONE);
      expect(detail()).toMatchObject({ loading: false, error: null, data: { gone: true } });
    }
  });

  it('shows its first read when the read after an event fails', async () => {
    const { store, asks, detail } = opened();
    void store.selectMemoryDoc('d1');
    void store.openMemory.refresh();
    await asks[1]!.answer(new ApiError('internal', 'disk full'));
    await asks[0]!.answer(doc('First'));
    expect(detail()).toMatchObject({ loading: false, error: null, data: { doc: { title: 'First' } } });
  });

  it('is never the one that was open before', async () => {
    const { store, asks, detail } = await shown();
    void store.openMemory.refresh();
    void store.selectMemoryDoc('d2');
    await asks[2]!.answer(memoryDoc({ id: 'd2', title: 'Other' }));
    await asks[1]!.answer(doc('Second'));
    expect(detail().data.doc?.title).toBe('Other');
  });

  it('is read again after an error, which stays until then', async () => {
    const { store, asks, detail } = opened();
    void store.selectMemoryDoc('d1');
    await asks[0]!.answer(new ApiError('internal', 'disk full'));
    void store.openMemory.refresh();
    expect(detail().error?.code).toBe('internal');
    await asks[1]!.answer(doc('First'));
    expect(detail()).toMatchObject({ error: null, data: { doc: { title: 'First' } } });
  });
});

describe('coming back to Memory while what is open is still being read', () => {
  it('reads it once more when that read ends, however it ends', async () => {
    for (const end of [doc('First'), new ApiError('internal', 'disk full')]) {
      const { store, asks, detail } = opened();
      void store.selectMemoryDoc('d1');
      store.openMemory.catchUp();
      store.openMemory.catchUp();
      expect(asks).toHaveLength(1);
      await asks[0]!.answer(end);
      expect(asks).toHaveLength(2);
      await asks[1]!.answer(doc('Changed'));
      expect(detail()).toMatchObject({ loading: false, error: null, data: { doc: { title: 'Changed' } } });
      expect(asks).toHaveLength(2);
    }
  });

  it('asks nothing more when a later read had the answer already', async () => {
    const { store, asks, detail } = opened();
    void store.selectMemoryDoc('d1');
    store.openMemory.catchUp();
    void store.openMemory.refresh();
    await asks[1]!.answer(doc('Changed'));
    await asks[0]!.answer(doc('First'));
    expect(detail().data.doc?.title).toBe('Changed');
    expect(asks).toHaveLength(2);
  });

  it('asks nothing more when the screen was left again first (#270)', async () => {
    const { store, asks } = opened();
    void store.selectMemoryDoc('d1');
    store.openMemory.catchUp();
    store.openMemory.leave();
    await asks[0]!.answer(doc('First'));
    expect(asks).toHaveLength(1);
  });

  it('owes nothing to the item opened after it, nor to another store', async () => {
    for (const other of ['item', 'store']) {
      const { store, asks } = opened();
      void store.selectMemoryDoc('d1');
      store.openMemory.catchUp();
      if (other === 'item') void store.selectMemoryDoc('d2');
      else store.openMemory.clear();
      const sent = asks.length;
      await asks[0]!.answer(doc('First'));
      if (other === 'item') await asks[1]!.answer(memoryDoc({ id: 'd2', title: 'Other' }));
      expect(asks).toHaveLength(sent);
    }
  });
});

describe('the annotation open in Memory', () => {
  const note = { id: 'a1', body: 'seen', created: '2026-09-01T09:00:00.000Z' };
  const holding = taskDetail({ short_id: 5, title: 'From', annotations: [note], annotations_total: 30, annotations_next_offset: 1 });
  const emptied = taskDetail({ short_id: 5, title: 'From' });
  const owner = graphResult('annotation:a1', [graphNode('annotation:a1'), graphNode('task:uuid-7', { label: 'To', short_id: 7 })], []);

  async function read() {
    const it = opened();
    void it.store.selectMemoryAnnotation('a1', 5);
    await it.asks[0]!.answer(holding);
    return it;
  }

  it('says which task it was moved to', async () => {
    const { store, asks, detail } = await read();
    void store.openMemory.refresh();
    expect(asks[1]!.params).toMatchObject({ ref: holding.id });
    await asks[1]!.answer(emptied);
    expect(asks[2]).toMatchObject({ method: 'graph.query', params: { root: 'annotation:a1' } });
    await asks[2]!.answer(owner);
    expect(detail().data).toMatchObject({ task: { title: 'From' }, movedTo: { shortId: 7, title: 'To' } });
  });

  it('a note that is saved once something else is open reads nothing again', async () => {
    const { store, asks, detail } = await read();
    void store.openMemory.annotate(holding.id, 'typed');
    void store.selectMemoryDoc('d1');
    await asks[2]!.answer(doc('Other'));
    await asks[1]!.answer({});
    expect(asks).toHaveLength(3);
    expect(detail().data).toMatchObject({ task: null, doc: { title: 'Other' } });
  });

  it('was removed, not moved, when nothing has it', async () => {
    const { store, asks, detail } = await read();
    void store.openMemory.refresh();
    await asks[1]!.answer(emptied);
    await asks[2]!.answer(GONE);
    expect(detail().data).toMatchObject({ task: { title: 'From' }, movedTo: null });
    expect(detail().data.gone).toBeFalsy();
  });

  it('keeps the older notes that were asked for when a refresh overtakes them', async () => {
    const { store, asks } = await read();
    void store.openMemory.loadOlder();
    void store.openMemory.refresh();
    expect(asks[2]!.params['annotations_limit']).toBe(asks[1]!.params['annotations_limit']);
    expect(asks[2]!.params['annotations_limit']).toBe(21);
  });

  it('shows a new title after "Show older", when the screen was opened again meanwhile', async () => {
    const { store, asks, detail } = await read();
    void store.openMemory.loadOlder();
    store.openMemory.catchUp();
    await asks[1]!.answer(holding);
    expect(asks[2]!.params['annotations_limit']).toBe(21);
    await asks[2]!.answer({ ...holding, title: 'Renamed' });
    expect(detail()).toMatchObject({ loading: false, data: { task: { title: 'Renamed' } } });
  });
});
