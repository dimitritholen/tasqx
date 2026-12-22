import { DEFAULT_GRAPH_FILTERS, DEFAULT_GRAPH_REQUEST } from './graph';
import { applyChange, emptyViews, importViews, loadViews, MemoryViewsStorage, parseViews, serializeViews } from './graphViews';
import type { GraphView } from './graphViews';
import { savedViews } from './savedViews';

function view(name: string, project: string | null = 'tasqx'): GraphView {
  return {
    project,
    name,
    request: { ...DEFAULT_GRAPH_REQUEST, root: 42 },
    filters: { ...DEFAULT_GRAPH_FILTERS, minConfidence: 0.4 },
    pins: { 'task:t1': { x: 1, y: 2 } },
    camera: { x: 0.5, y: 0.5, ratio: 1, angle: 0 },
    layout: 'forceatlas2',
  };
}

function parsed(text: string | null) {
  const result = parseViews(text ?? '');
  if (!result.ok) throw new Error(result.reason);
  return result.file;
}

describe('saved graph views', () => {
  it('starts empty when there is no file, and round-trips schema 1', async () => {
    const storage = new MemoryViewsStorage();
    expect(await loadViews(storage)).toEqual({ file: emptyViews(), notice: null });

    const file = await savedViews(storage).change({ put: [view('Around #42')] });
    expect(savedViews(storage).get()).toEqual({ views: file, notice: null });
    expect(JSON.parse(storage.text ?? '')).toMatchObject({ schema: 1, views: [{ name: 'Around #42', project: 'tasqx' }] });
    expect(await loadViews(storage)).toEqual({ file, notice: null });
  });

  it.each([
    ['not JSON', '{"schema":1,'],
    ['a wrong schema', '{"schema":2,"views":[]}'],
    ['a malformed view', '{"schema":1,"views":[{"name":""}]}'],
  ])('moves %s aside, starts an empty valid file and says so', async (_what, text) => {
    const storage = new MemoryViewsStorage(text);
    const { file, notice } = await loadViews(storage);
    expect(file).toEqual(emptyViews());
    expect(storage.quarantined).toEqual([text]);
    expect(notice).toMatch(/moved aside to graph-views\.json\.corrupt-1\.bak/);
    // The replacement is a valid, empty schema-1 file, not a missing one.
    expect(parseViews(storage.text ?? '')).toEqual({ ok: true, file: emptyViews() });
  });

  it('leaves a bad file alone that another window has replaced meanwhile, and reads that', async () => {
    const good = serializeViews(applyChange(emptyViews(), { put: [view('A')] }));
    const storage = new MemoryViewsStorage('not JSON');
    const read = storage.read.bind(storage);
    vi.spyOn(storage, 'read').mockImplementationOnce(async () => {
      const seen = await read();
      storage.text = good;
      return seen;
    });
    expect(await loadViews(storage)).toMatchObject({ file: { views: [{ name: 'A' }] }, notice: null });
    expect(storage.quarantined).toEqual([]);
  });

  it('a save that finds a bad file says where the views that were in it are now', async () => {
    const storage = new MemoryViewsStorage('not JSON');
    await savedViews(storage).change({ put: [view('A')] });
    const { views, notice } = savedViews(storage).get();
    expect(views.views.map((v) => v.name)).toEqual(['A']);
    expect(storage.quarantined).toEqual(['not JSON']);
    expect(notice).toMatch(/moved aside to graph-views\.json\.corrupt-1\.bak/);
  });

  it('changes only the view it names, so what another window saved stays', async () => {
    const storage = new MemoryViewsStorage();
    const saved = savedViews(storage);
    await saved.change({ put: [view('Mine')] });
    // The other window writes the same file, and this one is not told.
    storage.text = serializeViews(applyChange(parsed(storage.text), { put: [view('Theirs')] }));
    expect((await saved.change({ put: [view('Mine too')] }))?.views.map((v) => v.name)).toEqual(['Mine', 'Theirs', 'Mine too']);
    expect((await saved.change({ remove: [view('Mine')] }))?.views.map((v) => v.name)).toEqual(['Theirs', 'Mine too']);
  });

  it('keys views by project and name', () => {
    const deeper = { ...view('A'), request: { ...view('A').request, depth: 3 } };
    const file = applyChange(emptyViews(), { put: [view('A'), view('A', null), deeper] });
    expect(file.views.map((v) => [v.project, v.name, v.request.depth])).toEqual([
      [null, 'A', 2],
      ['tasqx', 'A', 3],
    ]);
    expect(applyChange(file, { remove: [view('A')] }).views).toHaveLength(1);
  });

  it('imports an export, replacing same-keyed views, and refuses a bad file whole', () => {
    const exported = serializeViews(applyChange(emptyViews(), { put: [{ ...view('A'), filters: DEFAULT_GRAPH_FILTERS }] }));
    const local = applyChange(emptyViews(), { put: [view('A'), view('B')] });
    const { change, notice } = importViews(exported);
    expect(notice).toBe('Imported 1 view.');
    const merged = applyChange(local, change);
    expect(merged.views).toHaveLength(2);
    expect(merged.views.find((v) => v.name === 'A')?.filters.minConfidence).toBe(0);

    expect(importViews('{"schema":7}')).toEqual({ change: {}, notice: 'Nothing imported: schema 7, expected 1.' });
  });
});
