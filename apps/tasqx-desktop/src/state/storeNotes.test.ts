import { connected } from '../test/connected';
import { fails, NOTE_CAPABILITIES, noteList, noteRow } from '../test/scripted';
import { DEFAULT_NOTE_FILTERS } from './notes';

describe('DashboardStore notes', () => {
  it('moves the open note to a newer list copy and never back to an older one', async () => {
    let rev = 2;
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': () => noteList([noteRow({ short_id: 1, body: `rev ${rev}`, _rev: rev })]),
    });
    store.selectNote(noteRow({ short_id: 1, body: 'rev 3', _rev: 3 }));

    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    expect(store.getState().selectedNote?.body).toBe('rev 3');

    rev = 4;
    await store.reloadNotes();
    expect(store.getState().selectedNote?.body).toBe('rev 4');
  });

  it('re-reads an open note the filtered list no longer holds, so its revision stays fresh', async () => {
    const { transport, store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': noteList([]),
      'note.get': noteRow({ short_id: 7, status: 'archived', _rev: 5 }),
    });
    store.selectNote(noteRow({ short_id: 7, _rev: 4 }));

    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);

    expect(transport.calls.find((call) => call.method === 'note.get')?.params).toEqual({ id: 'note-uuid-7' });
    expect(store.getState().selectedNote).toMatchObject({ status: 'archived', _rev: 5 });
    expect(store.getState().noteNotice).toBeNull();
  });

  it('closes the inspector with a notice when the open note is gone', async () => {
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': noteList([]),
      'note.get': fails('not_found', 'note not found: 7'),
    });
    store.selectNote(noteRow({ short_id: 7, _rev: 4 }));

    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);

    expect(store.getState().selectedNote).toBeNull();
    expect(store.getState().noteNotice).toBe('Note #7 is gone: it was removed elsewhere.');
  });

  it('says nothing of a note that is gone once another one is open', async () => {
    let answer!: (result: unknown) => void;
    const { store } = await connected({ 'core.capabilities': NOTE_CAPABILITIES, 'note.list': noteList([]), 'note.get': () => new Promise((resolve) => (answer = resolve)) });
    store.selectNote(noteRow({ short_id: 7 }));
    const read = store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    await vi.waitFor(() => expect(answer).toBeDefined());
    store.selectNote(noteRow({ short_id: 8 }));
    answer(fails('not_found', 'note not found: 7'));
    await read;
    expect(store.getState()).toMatchObject({ selectedNote: { short_id: 8 }, noteNotice: null });
  });

  it('appends the next page on loadMoreNotes, from the offset the last page named', async () => {
    const { transport, store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': (params: Record<string, unknown>) =>
        params['offset'] === 2
          ? noteList([noteRow({ short_id: 1 })], { total: 3, next_offset: null })
          : noteList([noteRow({ short_id: 3 }), noteRow({ short_id: 2 })], { total: 3, next_offset: 2 }),
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    expect(store.getState().notes.data).toMatchObject({ total: 3, nextOffset: 2 });

    await store.loadMoreNotes();

    expect(transport.calls.at(-1)?.params).toMatchObject({ offset: 2, status: 'open' });
    expect(store.getState().notes.data.notes.map((note) => note.short_id)).toEqual([3, 2, 1]);
    expect(store.getState().notes.data.nextOffset).toBeNull();
  });

  it('keeps every loaded page on a reload, reading them again from the top in one call', async () => {
    const page = (from: number, count: number) =>
      Array.from({ length: count }, (_, at) => noteRow({ short_id: 1000 - from - at }));
    const { transport, store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': (params: Record<string, unknown>) => {
        const offset = Number(params['offset'] ?? 0);
        const limit = Number(params['limit']);
        const next = offset + limit < 300 ? offset + limit : null;
        return noteList(page(offset, Math.min(limit, 300 - offset)), { total: 300, next_offset: next });
      },
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    await store.loadMoreNotes();
    await store.loadMoreNotes();
    expect(store.getState().notes.data.notes).toHaveLength(300);
    transport.clearCalls();

    await store.reloadNotes();

    expect(transport.calls.map((call) => call.params)).toEqual([{ status: 'open', limit: 300 }]);
    expect(store.getState().notes.data.notes).toHaveLength(300);
  });

  it('drops a row the next page repeats, when a note added between pages shifted it', async () => {
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': (params: Record<string, unknown>) =>
        params['offset'] === 2
          ? noteList([noteRow({ short_id: 2 }), noteRow({ short_id: 1 })], { total: 4, next_offset: null })
          : noteList([noteRow({ short_id: 3 }), noteRow({ short_id: 2 })], { total: 3, next_offset: 2 }),
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    await store.loadMoreNotes();
    expect(store.getState().notes.data.notes.map((note) => note.short_id)).toEqual([3, 2, 1]);
  });

  it('a reload repeats the filters last asked for, answered or not (#105, D307)', async () => {
    const answers: ((value: unknown) => void)[] = [];
    const { transport, store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': () => new Promise((resolve) => answers.push(resolve)),
    });
    // The first read is still out: a note captured now needs a read after it.
    void store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    const reload = store.reloadNotes();
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[1]!(noteList([noteRow({ short_id: 1 })]));
    await reload;
    expect(store.getState().notes.data.notes).toHaveLength(1);

    // Show moved to archived and has no answer yet when an event reloads.
    void store.runNotesQuery({ ...DEFAULT_NOTE_FILTERS, status: 'archived' });
    void store.reloadNotes();
    await vi.waitFor(() => expect(answers).toHaveLength(4));
    expect(transport.calls.at(-1)?.params).toMatchObject({ status: 'archived' });
  });

  it('a reload that overtakes "Load more" brings that page too', async () => {
    const all = Array.from({ length: 250 }, (_, at) => noteRow({ short_id: 1000 - at }));
    let hold = false;
    const answers: (() => void)[] = [];
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': (params: Record<string, unknown>) => {
        const [from, limit] = [Number(params['offset'] ?? 0), Number(params['limit'])];
        const page = noteList(all.slice(from, from + limit), { total: 250, next_offset: from + limit < 250 ? from + limit : null });
        return hold ? new Promise((resolve) => answers.push(() => resolve(page))) : page;
      },
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    hold = true;
    const more = store.loadMoreNotes();
    const reload = store.reloadNotes();
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[1]!();
    await reload;
    answers[0]!();
    await more;
    expect(store.getState().notes).toMatchObject({ loading: false, data: { nextOffset: 200 } });
    expect(store.getState().notes.data.notes).toHaveLength(200);
    hold = false;
    // Another question starts from its first page.
    await store.runNotesQuery({ ...DEFAULT_NOTE_FILTERS, status: 'archived' });
    await store.reloadNotes();
    expect(store.getState().notes.data.notes).toHaveLength(100);
  });

  it('keeps a page that answered well when the reload after it fails (#270)', async () => {
    const [first, second] = [noteRow({ short_id: 2 }), noteRow({ short_id: 1 })];
    const answers: ((value: unknown) => void)[] = [];
    let hold = false;
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': () => (hold ? new Promise((resolve) => answers.push(resolve)) : noteList([first], { total: 2, next_offset: 1 })),
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    hold = true;
    const more = store.loadMoreNotes();
    const reload = store.reloadNotes();
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[0]!(noteList([second], { total: 2, next_offset: null }));
    await more;
    expect(store.getState().notes.loading).toBe(true);
    answers[1]!(fails('internal', 'disk full'));
    await reload;
    expect(store.getState().notes).toMatchObject({ loading: false, error: { code: 'internal' }, data: { nextOffset: null } });
    expect(store.getState().notes.data.notes.map((note) => note.short_id)).toEqual([2, 1]);
  });

  it('adds no page of the notes before to another question', async () => {
    const answers: ((value: unknown) => void)[] = [];
    let hold = false;
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': () => (hold ? new Promise((resolve) => answers.push(resolve)) : noteList([noteRow({ short_id: 2 })], { total: 2, next_offset: 1 })),
    });
    await store.runNotesQuery(DEFAULT_NOTE_FILTERS);
    hold = true;
    const more = store.loadMoreNotes();
    void store.runNotesQuery({ ...DEFAULT_NOTE_FILTERS, status: 'archived' });
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[0]!(noteList([noteRow({ short_id: 1 })]));
    await more;
    expect(store.getState().notes).toMatchObject({ loading: true, data: { notes: [{ short_id: 2 }] } });
  });

  it('a write to a note that answers late leaves the note that is open now', async () => {
    const answers: ((note: unknown) => void)[] = [];
    const held = () => new Promise((resolve) => answers.push(resolve));
    const { store } = await connected({
      'core.capabilities': NOTE_CAPABILITIES,
      'note.list': noteList([noteRow({ short_id: 1 }), noteRow({ short_id: 2 })]),
      'note.update': held,
      'note.promote': () => held().then((note) => ({ note })),
    });
    const [first, second] = [noteRow({ short_id: 1 }), noteRow({ short_id: 2 })];
    const writes = [() => store.setNoteStatus(first, 'archived'), () => store.promoteNote(first, 'task')];
    for (const [at, write] of writes.entries()) {
      for (const open of [second, null]) {
        store.selectNote(first);
        const done = write();
        await vi.waitFor(() => expect(answers).toHaveLength(1));
        store.selectNote(open);
        answers.pop()!(noteRow({ short_id: 1, status: 'archived', _rev: 9 + at }));
        await done;
        expect(store.getState().selectedNote?.id).toBe(open?.id);
      }
    }
  });

  it('reloads nothing before a first read has set the filters', async () => {
    const { transport, store } = await connected({ 'core.capabilities': NOTE_CAPABILITIES });
    await store.reloadNotes();
    expect(transport.calls).toEqual([]);
  });
});
