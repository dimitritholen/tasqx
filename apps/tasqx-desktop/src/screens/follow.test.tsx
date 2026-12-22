import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { MemoryViewsStorage, setViewsStorage } from '../state/graphViews';
import { event, tail } from '../test/dashboard';
import { baselineScript, live, SUMMARY } from '../test/harness';
import type { Harness } from '../test/harness';
import { fails, GRAPH_CAPABILITIES, graphEdge, graphNode, graphResult, MEMORY_CAPABILITIES, memoryDoc, memoryHit, memoryListRow, NOTE_CAPABILITIES, noteList, noteRow, project, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/**
 * A change made elsewhere reaches the screen it is on (task 159): each screen
 * reads again after the events that change it, once for a burst, and what the
 * reader was doing stays as it was.
 */

const PAGE = taskList([taskRow({ short_id: 1 })]);

/** Twenty tasks closed at once, and the time their one read needs to be sent. */
async function burst(it: Harness, event: Record<string, unknown> = { entity: 'task', op: 'done' }): Promise<void> {
  it.transport.clearCalls();
  await act(async () => {
    for (let at = 1; at <= 20; at += 1) it.transport.pushEvent({ ...event, short_id: at, entity_id: `t${at}`, _rev: at + 6 });
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DEBOUNCE_MS + 100));
  });
}

const asked = (it: Harness, method: string, params: Record<string, unknown> = {}) =>
  it.transport.calls.filter((call) => call.method === method && Object.entries(params).every(([key, value]) => call.params[key] === value)).length;

describe('the project counts and the report', () => {
  let open = 7;
  const script = (): Script => ({
    'project.list': { count: 1, store_empty: false, projects: [project('alpha')] },
    'report.summary': (params: Record<string, unknown>) =>
      params['group_by'] === 'project' ? { ...SUMMARY, groups: params['filter'] === 'status:done' ? [] : [{ project: 'alpha', count: open }] } : SUMMARY,
  });
  beforeEach(() => void (open = 7));

  it('counts again once after twenty tasks were closed elsewhere, and keeps the focus', async () => {
    const it = await live(baselineScript(PAGE, script()), '#/projects');
    const row = await screen.findByRole('button', { name: /alpha.*7 open/ });
    row.focus();
    open = 3;
    await burst(it);
    expect(row).toHaveTextContent('3 open');
    expect(row).toHaveFocus();
    // Its open and its done count.
    expect(asked(it, 'report.summary', { group_by: 'project' })).toBe(2);
  });

  it('gives the focus of a project that is archived to the one in its place, and of the last one to the screen', async () => {
    const it = await live(baselineScript(PAGE, { ...script(), 'project.list': { count: 2, store_empty: false, projects: [project('alpha'), project('beta')] } }), '#/projects');
    (await screen.findByRole('button', { name: /^alpha/ })).focus();
    it.transport.script['project.list'] = { count: 1, store_empty: false, projects: [project('beta')] };
    await burst(it, { entity: 'project', op: 'archive' });
    expect(screen.getByRole('button', { name: /^beta/ })).toHaveFocus();
    it.transport.script['project.list'] = { count: 0, store_empty: false, projects: [] };
    await burst(it, { entity: 'project', op: 'archive' });
    expect(document.getElementById('main-content')).toHaveFocus();
  });

  it('gives the focus of a group that leaves the report to the last one left', async () => {
    let names = ['alpha', 'beta'];
    const grouped = { ...script(), 'report.summary': (params: Record<string, unknown>) => (params['group_by'] === 'project' ? { ...SUMMARY, groups: names.map((name) => ({ project: name, count: 1 })) } : SUMMARY) };
    const it = await live(baselineScript(PAGE, grouped), '#/reports');
    (await screen.findByRole('button', { name: 'beta' })).focus();
    names = ['alpha'];
    await burst(it);
    expect(screen.getByRole('button', { name: 'alpha' })).toHaveFocus();
  });

  it('leaves the focus alone that the reader took off the row before it went', async () => {
    const it = await live(baselineScript(PAGE, { ...script(), 'project.list': { count: 2, store_empty: false, projects: [project('alpha'), project('beta')] } }), '#/projects');
    const row = await screen.findByRole('button', { name: /^alpha/ });
    row.focus();
    row.blur();
    it.transport.script['project.list'] = { count: 1, store_empty: false, projects: [project('beta')] };
    await burst(it, { entity: 'project', op: 'archive' });
    expect(document.body).toHaveFocus();
  });

  it('builds the report again once, and never takes the table away', async () => {
    const it = await live(baselineScript(PAGE, script()), '#/reports');
    const table = await screen.findByRole('table', { name: 'Report' });
    within(table).getByRole('button', { name: 'alpha' }).focus();
    open = 3;
    await burst(it);
    expect(within(table).getByRole('row', { name: /^Total/ })).toHaveTextContent('3');
    expect(asked(it, 'report.summary', { group_by: 'project' })).toBe(1);
    act(() => it.controller.resync('gap: 3 dropped'));
    expect(table).toBeInTheDocument();
    expect(within(table).getByRole('button', { name: 'alpha' })).toHaveFocus();
  });
});

describe('Memory', () => {
  const docs = (...titles: string[]) => ({ count: titles.length, total: titles.length, next_offset: null, docs: titles.map((title) => memoryListRow({ id: title, title })) });
  const row = (title: string) => screen.getByText(title).closest<HTMLElement>('[role="row"]')!;
  const memory = (script: Script) => live(baselineScript(PAGE, { 'core.capabilities': MEMORY_CAPABILITIES, 'link.list': { count: 0, total: 0, next_offset: null, links: [] }, ...script }), '#/memory');

  it('lists what an agent wrote, once for a burst, with the focus on the same document', async () => {
    const it = await memory({ 'memory.list': docs('Runbook', 'Style') });
    await screen.findByText('Style');
    row('Style').focus();
    it.transport.script['memory.list'] = docs('Newest', 'Runbook', 'Style');
    await burst(it, { entity: 'doc', op: 'memory.add' });
    expect(screen.getByText('Newest')).toBeInTheDocument();
    expect(asked(it, 'memory.list')).toBe(1);
    expect(row('Style')).toHaveFocus();
    fireEvent.keyDown(row('Style'), { key: 'k' });
    expect(row('Runbook')).toHaveFocus();
  });

  it('puts the focus on the row in the place of one that was removed', async () => {
    const it = await memory({ 'memory.list': docs('Runbook', 'Style', 'Last') });
    await screen.findByText('Style');
    row('Style').focus();
    it.transport.script['memory.list'] = docs('Runbook', 'Last');
    await burst(it, { entity: 'doc', op: 'memory.remove' });
    expect(row('Last')).toHaveFocus();
  });

  it('does not read what is open while another screen is shown, and reads it on return', async () => {
    const it = await memory({ 'memory.list': docs('Runbook'), 'task.get': taskDetail({ short_id: 5, title: 'Before' }) });
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    act(() => void (window.location.hash = '#/reports'));
    await screen.findByRole('table', { name: 'Report' });
    it.transport.script['task.get'] = taskDetail({ short_id: 5, title: 'After' });
    await burst(it, { entity: 'task', op: 'modify' });
    expect(asked(it, 'task.get')).toBe(0);
    act(() => void (window.location.hash = '#/memory'));
    await screen.findByRole('heading', { name: 'After' });
  });

  it('reads what is open once more on a return during its first read', async () => {
    const it = await memory({ 'memory.list': docs('Runbook') });
    const answers: ((doc: unknown) => void)[] = [];
    it.transport.script['memory.get'] = () => new Promise((resolve) => answers.push(resolve));
    await it.user.click(await screen.findByText('Runbook'));
    act(() => void (window.location.hash = '#/reports'));
    await screen.findByRole('table', { name: 'Report' });
    act(() => void (window.location.hash = '#/memory'));
    await screen.findByText('Runbook');
    await act(async () => answers[0]!(memoryDoc({ id: 'Runbook', title: 'Before' })));
    await waitFor(() => expect(answers).toHaveLength(2));
    await act(async () => answers[1]!(memoryDoc({ id: 'Runbook', title: 'After' })));
    await screen.findByRole('heading', { name: 'After' });
  });

  it('says where the open annotation went, and shows it there when asked', async () => {
    const note = { id: 'a1', body: 'seen', created: '2026-09-01T09:00:00.000Z' };
    const [from, to] = [taskDetail({ short_id: 5, title: 'From', annotations: [note] }), taskDetail({ short_id: 7, title: 'To', annotations: [note] })];
    const it = await memory({ 'core.capabilities': GRAPH_CAPABILITIES, 'memory.list': docs('Runbook'), 'task.get': (params: Record<string, unknown>) => (params['ref'] === 7 ? to : from) });
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    it.transport.script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 7 ? to : { ...from, annotations: [] });
    it.transport.script['graph.query'] = graphResult('annotation:a1', [graphNode('annotation:a1'), graphNode(`task:${to.id}`, { label: 'To', short_id: 7 })], []);
    await burst(it, { entity: 'task', op: 'annotation.move' });
    expect(screen.getByRole('heading', { name: 'From' })).toBeInTheDocument();
    expect(screen.getByText('This annotation was moved to #7 “To”.')).toBeInTheDocument();
    expect(screen.getByLabelText('Add a note to #5')).toBeInTheDocument();
    await it.user.click(screen.getByRole('button', { name: 'Show it on #7' }));
    await screen.findByRole('heading', { name: 'To' });
    expect(screen.getByLabelText('Add a note')).toBeInTheDocument();
    expect(screen.queryByText(/This annotation was moved/)).toBeNull();
    expect(document.body).not.toHaveFocus();
  });

  it('gives the focus of a remove button that goes to the pane it was in', async () => {
    const it = await memory({ 'memory.list': docs('Runbook'), 'memory.get': memoryDoc({ id: 'Runbook', title: 'Runbook' }) });
    await it.user.click(await screen.findByText('Runbook'));
    (await screen.findByRole('button', { name: 'Remove document' })).focus();
    it.transport.script['memory.get'] = fails('not_found', 'no doc Runbook');
    await burst(it, { entity: 'doc', op: 'memory.remove' });
    expect(screen.getByRole('complementary', { name: 'Inspector' })).toContainElement(document.activeElement as HTMLElement);
  });

  it('shows no loading state while it reads again, and keeps the search that is typed', async () => {
    const it = await memory({ 'memory.list': docs('Runbook'), 'memory.search': { count: 1, matched: '"deploy"', hits: [memoryHit({ id: 'h1', kind: 'annotation', title: 'A hit' })] } });
    const search = screen.getByLabelText('Search', { selector: 'input' });
    await it.user.type(search, 'deploy');
    await screen.findByText('A hit');
    it.transport.script['memory.search'] = () => new Promise(() => undefined);
    await burst(it, { entity: 'task', op: 'annotation.add' });
    expect(asked(it, 'memory.search', { query: 'deploy' })).toBe(1);
    expect(screen.getByRole('grid', { name: 'Memory search results' })).not.toHaveAttribute('aria-busy');
    expect(search).toHaveValue('deploy');
    expect(search).toHaveFocus();
  });

  it('asks nothing after tasks were closed, which changes nothing here', async () => {
    const it = await memory({ 'memory.list': docs('Runbook') });
    await screen.findByText('Runbook');
    await burst(it);
    expect(asked(it, 'memory.list')).toBe(0);
  });

  it('reads the open document again, and says so when it was removed', async () => {
    const it = await memory({ 'memory.list': docs('Runbook'), 'memory.get': memoryDoc({ id: 'Runbook', title: 'Runbook', body: 'Old words' }) });
    await it.user.click(await screen.findByText('Runbook'));
    const pane = screen.getByRole('complementary', { name: 'Inspector' });
    await within(pane).findByText('Old words');
    it.transport.script['memory.get'] = memoryDoc({ id: 'Runbook', title: 'Runbook', body: 'New words' });
    await burst(it, { entity: 'doc', op: 'memory.update' });
    expect(within(pane).getByText('New words')).toBeInTheDocument();
    expect(asked(it, 'memory.get')).toBe(1);
    it.transport.script['memory.get'] = fails('not_found', 'no doc Runbook');
    await burst(it, { entity: 'doc', op: 'memory.remove' });
    expect(within(pane).getByText(/This document is gone/)).toBeInTheDocument();
    expect(within(pane).getByText('New words')).toBeInTheDocument();
    expect(within(pane).queryByRole('button', { name: 'Remove document' })).toBeNull();
  });
});

describe('Graph', () => {
  const [T1, T2, T3] = ['task:u1', 'task:u2', 'task:u3'];
  const drawn = (label: string, more = false) =>
    graphResult(
      T1,
      [graphNode(T1, { label: 'Root task', short_id: 1 }), graphNode(T2, { label, short_id: 2 }), ...(more ? [graphNode(T3, { label: 'Added since', short_id: 3 })] : [])],
      [graphEdge(T1, T2), ...(more ? [graphEdge(T1, T3)] : [])],
    );
  const nodes = () => within(screen.getByRole('grid', { name: 'Graph nodes' }));
  const notice = () => screen.queryByText(/The graph has changed/);
  const graph = (script: Script = {}, hash = '#/graph?root=1') => live(baselineScript(PAGE, { 'core.capabilities': GRAPH_CAPABILITIES, 'graph.query': drawn('Before'), ...script }), hash);
  beforeEach(() => setViewsStorage(new MemoryViewsStorage()));

  it('reads again once for a burst and shows it when nothing is selected', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    it.transport.script['graph.query'] = drawn('After', true);
    await burst(it);
    expect(asked(it, 'graph.query')).toBe(1);
    expect(nodes().getByText('After')).toBeInTheDocument();
    expect(nodes().getByText('Added since')).toBeInTheDocument();
    expect(notice()).toBeNull();
  });

  it('with a node selected says that there is newer data, and shows it when asked, without a read', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    await it.user.click(nodes().getByText('Before'));
    it.transport.script['graph.query'] = drawn('After', true);
    await burst(it);
    expect(nodes().getByText('Before')).toBeInTheDocument();
    expect(notice()).toBeInTheDocument();
    it.transport.clearCalls();
    await it.user.click(screen.getByRole('button', { name: 'Show the changes' }));
    expect(nodes().getByText('After')).toBeInTheDocument();
    expect(asked(it, 'graph.query')).toBe(0);
    expect(it.store.getState().graphSelection).toEqual({ kind: 'node', id: T2 });
    expect(notice()).toBeNull();
  });

  it('Escape leaves a field, then closes the pane, then clears the selection, and that shows what waited (task #256)', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    await it.user.click(nodes().getByText('Before'));
    it.transport.script['graph.query'] = drawn('After', true);
    await burst(it);
    await it.user.click(screen.getByLabelText('Find on graph'));
    const pane = () => screen.queryByRole('complementary', { name: 'Inspector' });
    const selected = () => it.store.getState().graphSelection;
    await it.user.keyboard('{Escape}');
    expect(pane()).toBeInTheDocument();
    await it.user.keyboard('{Escape}');
    expect(pane()).toBeNull();
    expect(selected()).toEqual({ kind: 'node', id: T2 });
    expect(notice()).toBeInTheDocument();
    await it.user.keyboard('{Escape}');
    expect(selected()).toBeNull();
    expect(notice()).toBeNull();
    expect(nodes().getByText('After')).toBeInTheDocument();
  });

  it('says nothing after a change that is not in the picture', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    await it.user.click(nodes().getByText('Before'));
    await burst(it);
    expect(asked(it, 'graph.query')).toBe(1);
    expect(notice()).toBeNull();
  });

  it('is read once more on a return during its first read', async () => {
    const answers: ((graph: unknown) => void)[] = [];
    await graph({ 'graph.query': () => new Promise((resolve) => answers.push(resolve)) });
    await waitFor(() => expect(answers).toHaveLength(1));
    act(() => void (window.location.hash = '#/reports'));
    await screen.findByRole('table', { name: 'Report' });
    act(() => void (window.location.hash = '#/graph?root=1'));
    await screen.findByLabelText('Root');
    expect(answers).toHaveLength(1);
    await act(async () => answers[0]!(drawn('Before')));
    await waitFor(() => expect(answers).toHaveLength(2));
    await act(async () => answers[1]!(drawn('After')));
    expect(nodes().getByText('After')).toBeInTheDocument();
  });

  it('keeps what was expanded', async () => {
    const hop = graphResult(T2, [graphNode(T2), graphNode('task:u9', { label: 'One hop on' })], [graphEdge(T2, 'task:u9')]);
    const it = await graph({ 'graph.query': (params: Record<string, unknown>) => (params['root'] === T2 ? hop : drawn('Before')) });
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    await it.user.click(nodes().getByText('Before'));
    await it.user.click(screen.getByRole('button', { name: 'Expand' }));
    await waitFor(() => expect(nodes().getByText('One hop on')).toBeInTheDocument());
    await burst(it);
    expect(asked(it, 'graph.query')).toBe(2);
    expect(nodes().getByText('One hop on')).toBeInTheDocument();
    expect(notice()).toBeNull();
  });

  it('stays on the task it opened with when another one leads the list', async () => {
    const it = await graph({}, '#/graph');
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    it.transport.script['task.list'] = taskList([taskRow({ short_id: 5 })]);
    await burst(it);
    expect(it.store.getState().tasks.data[0]?.short_id).toBe(5);
    expect(asked(it, 'graph.query', { root: 1 })).toBe(1);
    expect(asked(it, 'graph.query', { root: 5 })).toBe(0);
  });

  it('keeps the picture when reading it again fails, and says so', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    it.transport.script['graph.query'] = fails('internal', 'disk full');
    await burst(it);
    expect(nodes().getByText('Before')).toBeInTheDocument();
    expect(screen.getByText(/The graph could not be read again/)).toHaveTextContent('internal');
    it.transport.script['graph.query'] = drawn('After');
    await it.user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(nodes().getByText('After')).toBeInTheDocument());
  });

  it('stays on screen while the connection synchronizes', async () => {
    const it = await graph();
    await waitFor(() => expect(nodes().getByText('Before')).toBeInTheDocument());
    const grid = screen.getByRole('grid', { name: 'Graph nodes' });
    act(() => it.controller.resync('gap: 3 dropped'));
    expect(grid).toBeInTheDocument();
  });
});

describe('the focus in a list whose row goes', () => {
  it('in Recent activity goes to the row now in its place', async () => {
    const last = (newest: number) => tail([newest, newest - 1, newest - 2].map((id) => event(`e${id}`, 'done', { short_id: id })));
    const it = await live(baselineScript(PAGE, { 'event.list': last(3) }), '#/dashboard');
    const rows = () => [...screen.getByRole('region', { name: 'Activity' }).querySelectorAll<HTMLElement>('[data-row]')];
    await waitFor(() => expect(rows()).toHaveLength(3));
    rows()[2]!.focus();
    it.transport.script['event.list'] = last(4);
    await burst(it);
    expect(rows()[2]!.contains(document.activeElement)).toBe(true);
  });

  it('in the bars and tables of Charts goes to the one now in its place', async () => {
    const rows = [1, 2, 3].map((id) => taskRow({ short_id: id, title: `Task ${id}`, project: 'alpha' }));
    const it = await live(baselineScript(taskList(rows)), '#/charts?chart=treemap');
    const summary = await screen.findByText('Data table');
    await it.user.click(summary);
    const controls = () => screen.getByRole('table').querySelectorAll('button');
    controls()[1]!.focus();
    it.transport.script['task.list'] = taskList([rows[0]!, rows[2]!]);
    await burst(it);
    expect(controls()).toHaveLength(2);
    expect(controls()[1]).toHaveFocus();
  });

  it('in Notes goes to the note now in its place', async () => {
    const it = await live(baselineScript(PAGE, { 'core.capabilities': NOTE_CAPABILITIES, 'note.list': noteList([1, 2, 3].map((short_id) => noteRow({ short_id }))) }), '#/notes');
    const row = (id: number) => screen.getByText(`Note ${id}`).closest<HTMLElement>('[role="row"]')!;
    await screen.findByText('Note 2');
    row(2).focus();
    it.transport.script['note.list'] = noteList([1, 3].map((short_id) => noteRow({ short_id })));
    await burst(it, { entity: 'note', op: 'note.remove' });
    expect(row(3)).toHaveFocus();
  });
});

it('a screen that is not shown reads nothing until it is opened, and then what it missed', async () => {
  const script: Script = {
    'core.capabilities': GRAPH_CAPABILITIES,
    'graph.query': graphResult('task:u1', [graphNode('task:u1', { label: 'Before' })], []),
    'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
  };
  setViewsStorage(new MemoryViewsStorage());
  const it = await live(baselineScript(PAGE, script), '#/graph?root=1');
  await screen.findAllByText('Before');
  act(() => void (window.location.hash = '#/settings'));
  await screen.findByRole('heading', { level: 1, name: 'Settings' });
  it.transport.script['graph.query'] = graphResult('task:u1', [graphNode('task:u1', { label: 'After' })], []);
  await burst(it);
  await burst(it, { entity: 'doc', op: 'memory.add' });
  for (const method of ['graph.query', 'memory.list', 'memory.search', 'event.list']) expect(asked(it, method)).toBe(0);
  expect(asked(it, 'report.summary', { group_by: 'project' })).toBe(0);
  act(() => void (window.location.hash = '#/graph?root=1'));
  await screen.findAllByText('After');
  expect(asked(it, 'graph.query')).toBe(1);
});
