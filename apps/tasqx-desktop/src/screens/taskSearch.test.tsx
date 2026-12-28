import { act, screen, waitFor, within } from '@testing-library/react';

import { calls, daemon, goOffline, held, open, pane, title } from '../test/pane';
import { fails, graphNode, graphResult, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';
import type { Harness } from '../test/harness';

/** Ctrl+K finds tasks beside the commands (task #743, D388). */

const PLAN = taskRow({ short_id: 40, title: 'Write the jaarplan', project: 'move', status: 'done' });
const NOTED = { short_id: 41, title: 'Call the printer', project: 'website' };
const NO_HITS = { count: 0, total: 0, has_more: false, hits: [], matched: '' };
const noteHit = { id: 'note-1', kind: 'annotation', title: NOTED.title, source: 'task:#41', snippet: 'the jaarplan needs thick paper', rank: 1, standing: null, project: 'website', stale: null };

/** The graph's answer to whose note it is. */
const OWNER = graphResult('annotation:note-1', [graphNode('annotation:note-1'), graphNode('task:uuid-41', { label: NOTED.title, project: NOTED.project, short_id: 41 })], []);

const isSearch = ({ filter }: Record<string, unknown>) => String(filter).startsWith('title:');

/** A daemon whose title search answers by its filter. */
function finding(titles: (filter: string) => unknown, overrides: Script = {}): Script {
  const { script } = daemon();
  const pages = script['task.list'] as (params: Record<string, unknown>) => unknown;
  return {
    ...script,
    'task.list': (params: Record<string, unknown>) => (isSearch(params) ? titles(String(params['filter'])) : pages(params)),
    'memory.search': NO_HITS,
    ...overrides,
  };
}

const palette = () => screen.getByRole('dialog', { name: 'Command palette' });
const options = () => within(palette()).queryAllByRole('option').map((option) => option.textContent);
const searches = (it: Harness) => calls(it, 'task.list').filter(isSearch);

async function type(it: Harness, words: string): Promise<void> {
  await it.user.keyboard('{Control>}k{/Control}');
  await it.user.keyboard(words);
}

describe('searching tasks in the palette', () => {
  it('finds a task by words of its title, and says its number, project and that it is done', async () => {
    const it = await open(finding(() => taskList([PLAN])), '#/tasks');
    await type(it, 'jaarplan');
    const found = await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    expect(found).toHaveTextContent('#40');
    expect(found).toHaveTextContent('move');
    expect(found).toHaveTextContent('done');
  });

  it('asks for each word in the title, so that none reads as a filter term', async () => {
    const it = await open(finding(() => taskList([])), '#/tasks');
    await type(it, 'due.before:today or');
    await waitFor(() => expect(searches(it).at(-1)).toMatchObject({ filter: 'title:"due.before:today" title:or' }));
  });

  it.each([
    ['(', 'title:"("'],
    ['"', 'title:"\\""'],
    ['\\', 'title:"\\\\"'],
    ['x', 'title:x'],
  ])('searches for %s alone as well', async (typed, filter) => {
    const it = await open(finding(() => taskList([PLAN])), '#/tasks');
    await type(it, typed);
    await waitFor(() => expect(searches(it).at(-1)).toMatchObject({ filter }));
    expect(await within(palette()).findByRole('option', { name: /Write the jaarplan/ })).toBeInTheDocument();
  });

  it.each(['100', '#100'])('finds a task by its number, typed as %s, before anything else', async (typed) => {
    const it = await open(finding(() => taskList([PLAN])), '#/tasks');
    await type(it, typed);
    await waitFor(() => expect(options()).toHaveLength(2));
    expect(options()[0]).toContain('Task 100');
    expect(calls(it, 'task.get').at(-1)).toMatchObject({ ref: 100 });
  });

  it('finds a task by the text of a note, and shows that text', async () => {
    const it = await open(finding(() => taskList([]), { 'memory.search': { ...NO_HITS, count: 1, total: 1, hits: [noteHit] }, 'graph.query': OWNER }), '#/tasks');
    await type(it, 'thick pap');
    const found = await within(palette()).findByRole('option', { name: /Call the printer/ });
    expect(found).toHaveTextContent('needs thick paper');
    expect(found).toHaveTextContent('website');
    expect(calls(it, 'memory.search').at(-1)).toMatchObject({ query: '"thick"* "pap"*', scope: 'annotations' });
  });

  it('lists a task once that its title and its note both match', async () => {
    const it = await open(finding(() => taskList([taskRow(NOTED)]), { 'memory.search': { ...NO_HITS, count: 1, total: 1, hits: [noteHit] }, 'graph.query': OWNER }), '#/tasks');
    await type(it, 'printer');
    await waitFor(() => expect(options()).toHaveLength(1));
    await waitFor(() => expect(within(palette()).queryByText('Searching tasks…')).toBeNull());
    expect(options()).toHaveLength(1);
  });

  it('never lets a late answer replace a newer one', async () => {
    const slow = held();
    const it = await open(finding((filter) => (filter === 'title:j' ? slow.answer() : taskList([PLAN]))), '#/tasks');
    await type(it, 'j');
    await waitFor(() => expect(slow.waiting()).toBe(1));
    await it.user.keyboard('aarplan');
    await slow.release(taskList([taskRow({ short_id: 7, title: 'January' })]));
    await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    expect(options().join()).not.toContain('January');
  });

  it('sends one search at a time, and of what was typed meanwhile only the last', async () => {
    const slow = held();
    const it = await open(finding((filter) => (filter === 'title:j' ? slow.answer() : taskList([PLAN]))), '#/tasks');
    await type(it, 'j');
    await waitFor(() => expect(slow.waiting()).toBe(1));
    await it.user.keyboard('aarplan');
    await slow.release(taskList([]));
    await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    expect(searches(it).map(({ filter }) => filter)).toEqual(['title:j', 'title:jaarplan']);
  });

  it('opens by its uuid, from another screen, under the number it has now (D329)', async () => {
    const it = await open(finding(() => taskList([PLAN]), { 'task.get': ({ ref }: Record<string, unknown>) => (ref === PLAN.id ? taskDetail({ ...PLAN, short_id: 52 }) : fails('not_found', 'no such task')) }), '#/notes');
    await type(it, 'jaarplan');
    await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?sel=52'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(title()).toHaveTextContent('Write the jaarplan');
    expect(calls(it, 'task.get').map(({ ref }) => ref)).toEqual([PLAN.id]);
  });

  it('keeps the filter of the list on Tasks', async () => {
    const it = await open(finding(() => taskList([PLAN]), { 'task.get': () => taskDetail(PLAN) }), '#/tasks?filter=%2Bpaint');
    await type(it, 'jaarplan');
    await it.user.click(await within(palette()).findByRole('option', { name: /Write the jaarplan/ }));
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?filter=%2Bpaint&sel=40'));
    expect(pane()).toHaveTextContent('Write the jaarplan');
  });

  it('opens what an Enter was for that came before the answer', async () => {
    const it = await open(finding(() => taskList([])), '#/tasks');
    await type(it, '#100{Enter}');
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?sel=100'));
  });

  it('stays open and says so when the task was removed meanwhile', async () => {
    const it = await open(finding(() => taskList([PLAN]), { 'task.get': fails('not_found', 'no such task') }), '#/tasks');
    await type(it, 'jaarplan');
    await it.user.click(await within(palette()).findByRole('option', { name: /Write the jaarplan/ }));
    expect(await within(palette()).findByText('That task was removed.')).toBeInTheDocument();
    await it.user.keyboard('x');
    expect(within(palette()).queryByText('That task was removed.')).toBeNull();
  });

  it('opens the task that has the note, also when its number went to another task', async () => {
    const it = await open(
      finding(() => taskList([]), {
        'memory.search': { ...NO_HITS, count: 1, total: 1, hits: [noteHit] },
        'graph.query': OWNER,
        'task.get': ({ ref }: Record<string, unknown>) => (ref === 'uuid-41' ? taskDetail({ ...NOTED, short_id: 60 }) : taskDetail({ short_id: 41, id: 'uuid-other', title: 'Another task' })),
      }),
      '#/tasks',
    );
    await type(it, 'paper');
    await it.user.click(await within(palette()).findByRole('option', { name: /thick paper/ }));
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?sel=60'));
    expect(title()).toHaveTextContent('Call the printer');
  });

  it('does not open a task that was picked once something else is typed', async () => {
    const slow = held();
    const it = await open(finding(() => taskList([PLAN]), { 'task.get': slow.answer }), '#/tasks');
    await type(it, 'jaarplan');
    await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(slow.waiting()).toBe(1));
    await it.user.keyboard('n');
    await slow.release(taskDetail(PLAN));
    expect(palette()).toBeInTheDocument();
    expect(window.location.hash).toBe('#/tasks');
  });

  it('says that nothing matches only once the daemon has answered', async () => {
    const slow = held();
    const it = await open(finding(() => slow.answer()), '#/tasks');
    await type(it, 'z');
    expect(within(palette()).getByText('Searching tasks…')).toBeInTheDocument();
    await slow.release(taskList([]));
    expect(await within(palette()).findByText('No matching command or task')).toBeInTheDocument();
  });

  it('names the source that failed, and still shows what the other found', async () => {
    const it = await open(finding(() => taskList([PLAN]), { 'memory.search': fails('internal', 'index is locked') }), '#/tasks');
    await type(it, 'jaarplan');
    await within(palette()).findByRole('option', { name: /Write the jaarplan/ });
    expect(within(palette()).getByText(/Notes could not be searched: index is locked/)).toBeInTheDocument();
  });

  it('says that there are more than it shows', async () => {
    const it = await open(finding(() => taskList([PLAN], { total: 23 })), '#/tasks');
    await type(it, 'jaarplan');
    expect(await within(palette()).findByText(/Not every match is shown/)).toBeInTheDocument();
  });

  it('says that tasks cannot be searched while offline, and keeps the commands', async () => {
    const it = await open(finding(() => taskList([PLAN])), '#/tasks');
    await goOffline(it);
    await type(it, 'memory');
    expect(options()[0]).toContain('Go to Memory');
    expect(within(palette()).getByText(/Tasks can be searched once tasqx is back/)).toBeInTheDocument();
    await act(async () => undefined);
    expect(searches(it)).toEqual([]);
  });
});
