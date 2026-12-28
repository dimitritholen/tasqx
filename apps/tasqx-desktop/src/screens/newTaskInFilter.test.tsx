import { act, screen, waitFor, within } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { calls, daemon, goOffline, held, open, pane } from '../test/pane';
import { fails, project, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/** A new task beside a filter: where it lands, whether it can be seen, and whose the keys are (task #742). */

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });
const PROJECTS = { count: 2, store_empty: false, projects: [project('website', { default: true }), project('move')] };
const IN_MOVE = '#/tasks?filter=project%3Amove%20%2Bpaint';

const form = () => screen.getByRole('form', { name: 'New task' });
const field = (label: string) => within(form()).getByLabelText(label);
const row = (id: number) => document.querySelector<HTMLElement>(`[data-short-id="${id}"]`)!;
const news = () => screen.queryByText(/^Created #61/);

/** A daemon that files the new task as #61 in `into`, and lists it under the filters in `shows`. */
function filing(into: string | null, shows: string[] = [], overrides: Script = {}): Script {
  const made = { short_id: 61, id: 'uuid-61', title: 'Label the boxes', project: into };
  let isMade = false;
  return daemon({
    'project.list': PROJECTS,
    'task.list': ({ filter }: Record<string, unknown>) =>
      isMade && shows.includes(String(filter)) ? taskList([taskRow(made), ...PAGE.tasks], { total: 3 }) : PAGE,
    'task.add': () => {
      isMade = true;
      return { ...made, status: 'pending' };
    },
    'task.get': () => taskDetail(made),
    ...overrides,
  }).script;
}

async function make(it: Harness): Promise<void> {
  await it.user.keyboard('n');
  await it.user.type(field('Title'), 'Label the boxes');
  await it.user.click(within(form()).getByRole('button', { name: 'Create' }));
  await waitFor(() => expect(window.location.hash).toContain('sel=61'));
}

describe('a new task under a filter', () => {
  it.each([
    ['n', (it: Harness) => it.user.keyboard('n')],
    ['New', (it: Harness) => it.user.click(screen.getByRole('button', { name: 'New task' }))],
  ])('by %s starts in its project, with its tags', async (_, start) => {
    const it = await open(filing('move'), IN_MOVE);
    await start(it);
    expect(field('Project')).toHaveValue('move');
    expect(field('Tags')).toHaveValue('+paint');
  });

  it('takes the filter in use now, as long as nothing was typed', async () => {
    const it = await open(filing('move'), '#/tasks');
    await it.user.keyboard('n');
    expect(field('Project')).toHaveValue('');
    await act(async () => void (window.location.hash = IN_MOVE));
    act(() => row(1).focus());
    await it.user.keyboard('n');
    expect(field('Project')).toHaveValue('move');

    await it.user.keyboard('half');
    await act(async () => void (window.location.hash = '#/tasks?filter=project%3Awebsite'));
    act(() => row(1).focus());
    await it.user.keyboard('n');
    expect(field('Title')).toHaveValue('half');
    expect(field('Project')).toHaveValue('move');
  });
});

describe('a new task that the filter hides', () => {
  it('is announced with its project, and opens from there', async () => {
    const it = await open(filing('website'), IN_MOVE);
    await make(it);
    expect(await screen.findByText('Created #61 “Label the boxes” in website. The current filter hides it.')).toBeInTheDocument();
    expect(news()!.closest('[role="status"]')).not.toBeNull();

    await it.user.click(within(pane()).getByRole('button', { name: /^Close pane/ }));
    await waitFor(() => expect(screen.queryByRole('complementary', { name: 'Inspector' })).toBeNull());
    await it.user.click(row(1));
    await it.user.click(screen.getByRole('button', { name: 'Open #61' }));
    expect(window.location.hash).toContain('sel=61');
    expect(await within(pane()).findByRole('heading', { name: 'Label the boxes' })).toBeInTheDocument();
  });

  it('goes unmentioned when the filter shows it', async () => {
    const it = await open(filing('move', ['project:move +paint']), IN_MOVE);
    await make(it);
    await waitFor(() => expect(calls(it, 'task.list').filter(({ sort }) => String(sort) === '-created')).toHaveLength(1));
    await act(async () => {});
    expect(news()).toBeNull();
  });

  it('is no longer said to be hidden under another filter, or once dismissed', async () => {
    const it = await open(filing(null), IN_MOVE);
    await make(it);
    expect(await screen.findByText(/without a project\. The current filter hides it\.$/)).toBeInTheDocument();
    await act(async () => void (window.location.hash = '#/tasks'));
    expect(news()).toBeNull();
    await act(async () => void (window.location.hash = IN_MOVE));
    await it.user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(news()).toBeNull();
    expect(document.body).not.toHaveFocus();
  });

  it('says so when it could not find out', async () => {
    const it = await open(
      filing('website', [], { 'task.list': ({ sort }: Record<string, unknown>) => (String(sort) === '-created' ? fails('internal', 'busy') : PAGE) }),
      IN_MOVE,
    );
    await make(it);
    expect(await screen.findByText(/in website\. Could not check whether the current filter shows it: busy$/)).toBeInTheDocument();
  });

  it('is said of the filter in use when the answer comes', async () => {
    const answer = held();
    const it = await open(filing('website', [], { 'task.add': answer.answer }), '#/tasks');
    await it.user.keyboard('n');
    await it.user.type(field('Title'), 'Label the boxes');
    await it.user.click(within(form()).getByRole('button', { name: 'Create' }));
    await act(async () => void (window.location.hash = IN_MOVE));
    await answer.release({ short_id: 61, id: 'uuid-61', title: 'Label the boxes', project: 'website' });
    expect(await screen.findByText(/The current filter hides it\.$/)).toBeInTheDocument();
  });
});

describe('the keys beside an open form', () => {
  it('n goes back to the form and keeps its text; what is typed next is text', async () => {
    const it = await open(filing('website'), '#/tasks?sel=1');
    await it.user.keyboard('n');
    await it.user.keyboard('half');
    act(() => row(1).focus());
    await it.user.keyboard('n');
    expect(field('Title')).toHaveFocus();
    await it.user.keyboard(' done');
    expect(field('Title')).toHaveValue('half done');
    expect(calls(it, 'task.done')).toEqual([]);
  });

  it('n goes back to it while offline too, where its text is kept', async () => {
    const it = await open(filing('website'), '#/tasks?sel=1');
    await it.user.keyboard('nhalf');
    await goOffline(it);
    act(() => row(1).focus());
    await it.user.keyboard('n');
    expect(field('Title')).toHaveFocus();
  });
});
