import { act, screen, within } from '@testing-library/react';

import { held } from '../test/pane';
import { project } from '../test/scripted';
import { bulks, click, count, inPane, keys, many, pane, pause, question, selected, selecting } from '../test/selecting';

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
const refs = (...ids: number[]) => ids.map((id) => ({ ref: `uuid-${id}`, expected_rev: 1 }));

it('sends only what was chosen, as one step, after a question that says it all', async () => {
  const { it } = await opened(tagged(['web', 'old'], ['old'], ['old', 'api']));
  expect(ask()).toBeDisabled();
  await it.user.selectOptions(field('Project'), 'tasqx');
  await it.user.selectOptions(field('Priority'), 'None');
  await it.user.type(field('Due'), 'fri');
  await it.user.type(field('Add tags'), '+new now');
  await it.user.click(field('+old'));
  await it.user.click(ask());
  await pause();
  expect(question()).toHaveTextContent('Change 3 tasks?');
  for (const line of ['Project: tasqx', 'Priority: none', 'Due: 2027-01-01', 'Add +new +now', 'Remove +old', '#2']) expect(question()).toHaveTextContent(line);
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
  expect(question()).toHaveTextContent('Due: none');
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

it('what was typed goes with the selection it was typed for', async () => {
  const { it } = await opened();
  await it.user.type(field('Due'), 'fri');
  await click(it, 2);
  expect(selected()).toEqual([2]);
  await click(it, 3, 'Control');
  expect(field('Due')).toHaveValue('');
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
