import { act, screen, within } from '@testing-library/react';

import { held } from '../test/pane';
import { fails, project } from '../test/scripted';
import { bulks, click, count, inPane, keys, many, pane, pause, question, refs, row, selecting } from '../test/selecting';
import { whatIsLost } from './lost';

/** One form that changes the fields and tags of all selected tasks (D397). */

const tagged = (...tags: string[][]) => many(tags.length).map((row, at) => ({ ...row, tags: tags[at]! }));

/** All the tasks of `rows` selected, and the pane open on them. */
async function opened(rows = many(3), overrides = {}) {
  const made = await selecting(rows, '#/tasks?sel=1', { 'project.list': { count: 1, store_empty: false, projects: [project('tasqx')] }, ...overrides });
  await click(made.it, rows.length, 'Shift');
  await made.it.user.click(screen.getByRole('button', { name: `Change the ${rows.length} selected tasks` }));
  return made;
}
const field = (name: string) => within(pane()).getByLabelText(name);
const ask = () => inPane('Change…');

it('sends only what was chosen, as one step, after a question that says it all', async () => {
  const { it } = await opened(tagged(['web', 'old'], ['old'], ['old', 'api']));
  expect(ask()).toBeDisabled();
  await it.user.selectOptions(field('Project'), 'tasqx');
  await it.user.selectOptions(field('Priority'), 'No priority');
  await it.user.type(field('Due'), 'fri');
  await it.user.type(field('Add tags'), '+new now');
  await it.user.click(field('+old'));
  await it.user.click(ask());
  await pause();
  expect(question()).toHaveTextContent('Change 3 tasks?');
  for (const line of ['Project: “tasqx”', 'No priority', 'Due: 2027-01-01', 'Add +new +now', 'Remove +old', '#2']) expect(question()).toHaveTextContent(line);
  await it.user.click(inPane('Change tasks'));
  await pause();
  // The day is the one the question showed, also when the yes comes after midnight.
  expect(bulks(it, false)).toEqual([
    {
      tasks: refs(1, 2, 3),
      changes: [
        { method: 'tag.add', params: { tags: ['new', 'now'] } },
        { method: 'tag.remove', params: { tags: ['old'] } },
        { method: 'task.modify', params: { set: { project: 'tasqx', priority: null, due: '2027-01-01T00:00:00Z' } } },
      ],
    },
  ]);
  expect(screen.getByText('Changed 3 tasks: tags, project, priority, due')).toBeVisible();
  expect(screen.getAllByRole('button', { name: 'Undo' })).toHaveLength(1);
  expect(pane()).toContainElement(document.activeElement as HTMLElement);
  // They are still in the list, so they stay selected, and the form is empty for the next change.
  expect(count()).toBe('All 3 selected');
  expect(field('Due')).toHaveValue('');
  expect(ask()).toBeDisabled();
});

it('none clears the due date', async () => {
  const { it } = await opened();
  await it.user.type(field('Due'), 'none');
  await it.user.click(ask());
  await pause();
  expect(question()).toHaveTextContent('No due date');
  expect(bulks(it, true)[0]!['changes']).toEqual([{ method: 'task.modify', params: { set: { due: null } } }]);
});

it('a date that counts from today is refused in words, as in the CLI', async () => {
  const { it } = await opened();
  await it.user.type(field('Due'), '+3d');
  expect(field('Due')).toHaveAccessibleDescription(/“\+3d” counts from today, so all of them would get the same date/);
  await it.user.type(field('Due'), '{Enter}');
  expect(ask()).toBeDisabled();
  expect(bulks(it, true)).toEqual([]);
});

it('a date that cannot be read is a fault of the change and not of the tasks, and what was typed stays', async () => {
  const { it, server } = await opened();
  for (const id of [1, 2, 3]) server.against.set(id, { code: 'bad_request', message: 'could not parse date: "frb"' });
  await it.user.type(field('Due'), 'frb');
  await it.user.click(ask());
  await pause();
  expect(within(question()).getAllByText(/could not parse date/)).toHaveLength(1);
  expect(within(question()).queryByRole('button', { name: /^Take/ })).toBeNull();
  expect(inPane('Change tasks')).toBeDisabled();
  await it.user.click(inPane('Keep them'));
  expect(field('Due')).toHaveValue('frb');
});

it('only a tag that all of them have can be removed, also when the selection changes after it was chosen', async () => {
  const { it } = await opened(tagged(['old', 'web'], ['old', 'web'], ['web']));
  expect(within(pane()).getAllByRole('checkbox')).toHaveLength(1);
  await click(it, 3, 'Control');
  await it.user.click(field('+old'));
  await click(it, 3, 'Control');
  expect(within(pane()).queryByLabelText('+old')).toBeNull();
  expect(ask()).toBeDisabled();
});

it('without such a tag it says so', async () => {
  await opened(tagged(['a'], ['b']));
  expect(pane()).toHaveTextContent('No tag is on all of them.');
});

it.each(['in +3 days', 'on -1d 9am'])('%s counts from today too', async (date) => {
  const { it } = await opened();
  await it.user.type(field('Due'), date);
  expect(field('Due')).toHaveAccessibleDescription(/counts from today/);
  expect(ask()).toBeDisabled();
});

it('a task that cannot do without its date is named, with a way out', async () => {
  const { it, server } = await opened();
  server.against.set(2, { code: 'bad_request', message: 'remind:-1h is measured from `due`, and this task has none — set due:, or give remind: an absolute date' });
  await it.user.type(field('Due'), 'none');
  await it.user.click(ask());
  await pause();
  expect(question()).toHaveTextContent(/This one refuses: remind:-1h is measured from `due`.*#2/);
  await it.user.click(inPane('Take #2 out of the selection'));
  await pause();
  await it.user.click(inPane('Change tasks'));
  await pause();
  expect(bulks(it, false).map(({ tasks }) => tasks)).toEqual([refs(1, 3)]);
});

it('a task goes by its id only when that can be nothing else: one from an import can read as the number of another', async () => {
  const real = '019b4075-1111-7000-8000-000000000001';
  const { it } = await opened(many(3).map((each, at) => ({ ...each, id: ['42', real, 'x'][at]! })));
  await it.user.type(field('Due'), 'fri');
  await it.user.click(ask());
  await pause();
  expect((bulks(it, true)[0]!['tasks'] as { ref: unknown }[]).map(({ ref }) => ref)).toEqual([1, real, 3]);
});

describe('what was typed', () => {
  const typed = async () => {
    const made = await opened();
    await made.it.user.type(field('Due'), 'fri');
    return made;
  };

  it('is there again with a selection after the list left only one, and after another screen', async () => {
    const { it, server } = await typed();
    server.rows = server.rows.slice(0, 1);
    act(() => it.transport.pushEvent({ op: 'done', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 2 }));
    await pause(400);
    expect(count()).toBe('');
    expect(whatIsLost(it.store, 0).unsaved).toEqual([{ what: 'a change to several tasks', text: 'Due: fri' }]);
    server.rows = many(3);
    act(() => it.transport.pushEvent({ op: 'add', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 3 }));
    await pause(400);
    act(() => void (window.location.hash = '#/notes'));
    await pause();
    act(() => void (window.location.hash = '#/tasks?sel=1'));
    await pause(400);
    await click(it, 2, 'Control');
    expect(field('Due')).toHaveValue('fri');
  });

  it.each(['Clear', 'Escape'])('goes with %s, by which the reader lets the selection go', async (how) => {
    const { it } = await typed();
    if (how === 'Clear') await it.user.click(screen.getByRole('button', { name: 'Clear the selection' }));
    else {
      act(() => row(3).focus());
      await keys(it, '{Escape}');
    }
    expect(whatIsLost(it.store, 0).unsaved).toEqual([]);
    await click(it, 2, 'Control');
    expect(field('Due')).toHaveValue('');
  });

  it('stays when Done was the change that was sent, or nothing was', async () => {
    const { it, server } = await opened(many(5));
    await it.user.type(field('Due'), 'fri');
    const undo = held();
    it.transport.script['event.revert'] = undo.answer;
    await it.user.click(ask());
    await pause();
    await act(async () => void it.store.task.steps.undo());
    await it.user.click(inPane('Change tasks'));
    await it.user.click(inPane('Keep them'));
    await undo.release({ step: 4, changes: [{ short_id: 9, title: 'Other', reverted: { op: 'done' }, restored: {} }] });
    await pause();
    expect(bulks(it, false)).toEqual([]);
    expect(field('Due')).toHaveValue('fri');
    await it.user.click(inPane(/^Done/));
    await pause();
    await it.user.click(inPane('Mark done'));
    await pause();
    server.rows = many(3);
    act(() => it.transport.pushEvent({ op: 'add', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 2 }));
    await pause(400);
    await click(it, 1);
    await click(it, 2, 'Control');
    expect(field('Due')).toHaveValue('fri');
  });

  it('is one change to a window that closes while it is being sent, and is kept when it is refused', async () => {
    const { it } = await typed();
    const answer = held();
    const run = it.transport.script['task.bulk'] as (params: Record<string, unknown>) => unknown;
    it.transport.script['task.bulk'] = (params: Record<string, unknown>) => (params['dry_run'] === true ? run(params) : answer.answer());
    await it.user.click(ask());
    await pause();
    await it.user.click(inPane('Change tasks'));
    await pause();
    expect(whatIsLost(it.store, 1)).toMatchObject({ unsaved: [], sending: [{ what: 'a change to several tasks' }] });
    await answer.release(fails('internal', 'no room'));
    expect(whatIsLost(it.store, 0).unsaved).toHaveLength(1);
  });
});

it('the choice of None counts as something typed', async () => {
  const { it } = await opened();
  await it.user.selectOptions(field('Project'), 'No project');
  expect(whatIsLost(it.store, 0).unsaved).toEqual([{ what: 'a change to several tasks', text: 'Project: none' }]);
});

it.each(['a  b', ' none ', 'none'])('the project “%s” is sent by its exact name', async (name) => {
  const { it } = await opened(many(3), { 'project.list': { count: 1, store_empty: false, projects: [project(name)] } });
  const choice = [...(field('Project') as HTMLSelectElement).options].at(-1)!;
  await it.user.selectOptions(field('Project'), choice);
  await it.user.click(ask());
  await pause();
  expect(bulks(it, true)[0]!['changes']).toEqual([{ method: 'task.modify', params: { set: { project: name } } }]);
});

it.each([['none', 'none'], ['no project', null], ['two  spaces', 'two  spaces']])('the question tells the project “%s” from no project', async (choice, sent) => {
  const { it } = await opened(many(3), { 'project.list': { count: 1, store_empty: false, projects: [project(sent ?? 'x')] } });
  const options = [...(field('Project') as HTMLSelectElement).options];
  await it.user.selectOptions(field('Project'), options[sent === null ? 1 : 2]!);
  await it.user.click(ask());
  await pause();
  const line = [...question().querySelectorAll('p')][1]!;
  expect(line.textContent).toBe(sent === null ? 'No project' : `Project: “${choice}”`);
});

it('a ticked tag is removed as it is, with the plus that it begins with', async () => {
  const { it } = await opened(tagged(['+x', 'x'], ['+x', 'x']));
  await it.user.click(field('++x'));
  await it.user.click(ask());
  await pause();
  expect(bulks(it, true)[0]!['changes']).toEqual([{ method: 'tag.remove', params: { tags: ['+x'] } }]);
});

it('a letter typed in the form is no key of the list', async () => {
  const { it } = await opened();
  await it.user.click(field('Due'));
  await keys(it, 'd');
  expect(field('Due')).toHaveValue('d');
  expect(bulks(it, true)).toEqual([]);
});

it('while Ctrl+A is being read there is no form to send, and what was typed is there after it', async () => {
  const { it } = await opened();
  await it.user.type(field('Due'), 'fri');
  act(() => inPane(/^Done/).focus());
  const list = it.transport.script['task.list'] as (params: Record<string, unknown>) => unknown;
  const answer = held();
  it.transport.script['task.list'] = (params: Record<string, unknown>) => (params['limit'] === 10_000 ? answer.answer() : list(params));
  await keys(it, '{Control>}a{/Control}');
  expect(within(pane()).getByRole('heading', { level: 2 })).toHaveTextContent('Selecting all…');
  expect(within(pane()).queryByRole('form')).toBeNull();
  await keys(it, '{Enter}');
  expect(bulks(it, true)).toEqual([]);
  it.transport.script['task.list'] = list;
  await answer.release(list({ filter: '@working', limit: 10_000 }));
  await pause();
  expect(count()).toBe('All 3 selected');
  expect(field('Due')).toHaveValue('fri');
});
