import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import type { Harness } from '../test/harness';
import { button, daemonOf, elsewhere, held, onProjects, row, sentTo, showArchived, three } from '../test/projects';
import { COUNT_LIMIT_MS } from './projectCounts';
import { fails, project, PROJECT_CAPABILITIES, SCRIPTED_CAPABILITIES } from '../test/scripted';

/** The default project, and archiving, from the Projects screen (#106). */

const question = (name: string) => screen.getByRole('group', { name: `Archive ${name}` });

/** The answer that the question about `name` waits with until it knows what it says. */
async function confirm(it: Harness, name: string): Promise<void> {
  const archive = within(question(name)).getByRole('button', { name: 'Archive' });
  await waitFor(() => expect(archive).toBeEnabled());
  await it.user.click(archive);
}

describe('the default project', () => {
  it('moves to another one, says what it was, and leaves the focus on the row', async () => {
    const it = await onProjects(three());
    expect(screen.queryByRole('button', { name: 'Set default to alpha' })).toBeNull();
    button('Set default to beta').focus();
    await it.user.keyboard('{Enter}');
    expect(sentTo(it, 'project.use')).toEqual([{ name: 'beta' }]);
    expect(await screen.findByText('beta now the default, was alpha.')).toBeInTheDocument();
    await waitFor(() => expect(row('beta')).toHaveTextContent('default'));
    await waitFor(() => expect(row('beta')).toHaveFocus());
    expect(button('Set default to alpha')).toBeInTheDocument();
  });

  it('that is refused says why at its row', async () => {
    const it = await onProjects(three(), { 'project.use': fails('conflict', 'project is archived: beta') });
    await it.user.click(button('Set default to beta'));
    expect(within(row('beta')!.closest('li')!).getByRole('alert')).toHaveTextContent('project is archived: beta');
  });
});

describe('archiving', () => {
  it('says first what it does to the open tasks and the default, and Keep sends nothing', async () => {
    const it = await onProjects(three());
    await waitFor(() => expect(row('alpha')).toHaveTextContent('3 open'));
    await it.user.click(button('Archive alpha'));
    expect(question('alpha')).toHaveTextContent('3 open tasks left in it, 1 overdue');
    expect(question('alpha')).toHaveTextContent('It is your default project');
    expect(within(question('alpha')).getByRole('button', { name: 'Keep' })).toHaveFocus();
    await it.user.keyboard('{Escape}');
    expect(screen.queryByRole('group', { name: 'Archive alpha' })).toBeNull();
    expect(button('Archive alpha')).toHaveFocus();
    expect(sentTo(it, 'project.archive')).toEqual([]);
  });

  it('takes the row away, says what the engine did, and gives the focus to the next project', async () => {
    const it = await onProjects(three());
    await waitFor(() => expect(row('alpha')).toHaveTextContent('3 open'));
    await it.user.click(button('Archive alpha'));
    await confirm(it, 'alpha');
    await waitFor(() => expect(sentTo(it, 'project.archive')).toEqual([{ name: 'alpha' }]));
    expect(await screen.findByText(/^alpha archived\. 3 open tasks left in it, 1 overdue\. It was your default project/)).toBeInTheDocument();
    await waitFor(() => expect(row('alpha')).toBeNull());
    expect(row('beta')).toHaveFocus();
    expect(showArchived()).toHaveAccessibleName('Show archived (2)');
  });

  it('asks again when its open tasks change under the question', async () => {
    const daemon = three();
    const it = await onProjects(daemon);
    await waitFor(() => expect(row('alpha')).toHaveTextContent('3 open'));
    await it.user.click(button('Archive alpha'));
    daemon.open['alpha'] = { count: 4, overdue: 1 };
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'add', entity_id: 't9', short_id: 9, _rev: 1 });
      await new Promise((resolve) => setTimeout(resolve, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(question('alpha')).toHaveTextContent('4 open tasks left in it');
    expect(within(question('alpha')).queryByRole('button', { name: 'Archive' })).toBeNull();
    expect(within(question('alpha')).getByRole('button', { name: 'I have read it' })).toBeInTheDocument();
  });

  it('that another window did first takes the question away and says so', async () => {
    const daemon = three();
    const it = await onProjects(daemon);
    await it.user.click(button('Archive alpha'));
    daemon.projects = daemon.projects.map((each) => (each.name === 'alpha' ? { ...each, archived: true, default: false } : each));
    await elsewhere(it, 'archive');
    expect(screen.getByText('alpha is archived already; it was not archived from here.')).toBeInTheDocument();
    expect(row('beta')).toHaveFocus();
  });

  it('answered late leaves the question that was opened since', async () => {
    const answer = held({ name: 'alpha', archived: true, default_cleared: true, open_tasks: 3, open_overdue: 1 });
    const it = await onProjects(three(), { 'project.archive': answer.reply });
    await it.user.click(button('Archive alpha'));
    await confirm(it, 'alpha');
    await waitFor(() => expect(sentTo(it, 'project.archive')).toHaveLength(1));
    await it.user.click(button('Archive beta'));
    await answer.release();
    expect(question('beta')).toBeInTheDocument();
  });

  it('that got no answer is named as a change to that project', async () => {
    const it = await onProjects(three(), { 'project.archive': fails('transport_unavailable', 'socket closed') });
    await it.user.click(button('Archive alpha'));
    await confirm(it, 'alpha');
    expect(await screen.findByText(/What you sent got no answer: a change to project “alpha”/)).toBeInTheDocument();
    // In words and not by its id: with another store open there is no project to look it up by.
    expect(it.store.getState().unanswered).toEqual({ 'project-alpha': 'a change to project “alpha”' });
  });
});

describe('the open tasks of a project', () => {
  const yes = () => within(question('alpha')).getByRole('button', { name: 'Archive' });
  const again = 'It changed while you were reading.';

  /** The counts of the projects, answered by `count`; every other report as before. */
  const counting = (count: () => unknown) => ({ 'report.summary': (params: Record<string, unknown>) => (params['group_by'] === 'project' ? count() : { groups: [] }) });

  it('are no number while they are read, and archiving waits for them', async () => {
    const answer = held({ groups: [{ project: 'alpha', count: 3, overdue: 1 }] });
    const it = await onProjects(three(), counting(answer.reply));
    expect(row('alpha')).not.toHaveTextContent(/open|done|\d/);
    await it.user.click(button('Archive alpha'));
    expect(yes()).toBeDisabled();
    expect(yes()).toHaveAccessibleDescription('Its open tasks are being counted. Archive waits for that.');
    await answer.release();
    await waitFor(() => expect(yes()).toBeEnabled());
    expect(question('alpha')).toHaveTextContent('left in it');
    expect(question('alpha')).not.toHaveTextContent(again);
    expect(question('alpha')).not.toHaveTextContent('being counted');
  });

  it('that cannot be read are said to be so, and it can be archived knowing that', async () => {
    const it = await onProjects(three(), counting(() => fails('internal', 'no')));
    expect(await screen.findByText('Could not count the tasks: internal')).toBeInTheDocument();
    expect(row('alpha')).not.toHaveTextContent(/open|done|\d/);
    await it.user.click(button('Archive alpha'));
    expect(question('alpha')).toHaveTextContent('How many open tasks it has could not be read.');
    await confirm(it, 'alpha');
    await waitFor(() => expect(sentTo(it, 'project.archive')).toEqual([{ name: 'alpha' }]));
  });

  it('that never come are given up after a few seconds, also on the yes', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const it = await onProjects(three(), counting(() => new Promise(() => {})));
      fireEvent.click(button('Archive alpha'));
      expect(yes()).toBeDisabled();
      await act(() => vi.advanceTimersByTimeAsync(COUNT_LIMIT_MS + 100));
      expect(question('alpha')).toHaveTextContent('How many open tasks it has could not be read.');
      expect(yes()).toBeEnabled();
      fireEvent.click(yes());
      await act(() => vi.advanceTimersByTimeAsync(COUNT_LIMIT_MS + 100));
      expect(sentTo(it, 'project.archive')).toEqual([{ name: 'alpha' }]);
    } finally {
      vi.useRealTimers();
    }
  });

  it('are read again on the yes, and one that became late since is asked about first', async () => {
    const daemon = three();
    const it = await onProjects(daemon);
    await it.user.click(button('Archive alpha'));
    await waitFor(() => expect(yes()).toBeEnabled());
    // A deadline that passes sends no event.
    daemon.open['alpha'] = { count: 3, overdue: 2 };
    await confirm(it, 'alpha');
    await waitFor(() => expect(question('alpha')).toHaveTextContent(again));
    expect(question('alpha')).toHaveTextContent('3 open tasks left in it, 2 overdue');
    expect(row('alpha')).toHaveTextContent('3 open');
    expect(sentTo(it, 'project.archive')).toEqual([]);
    await it.user.click(within(question('alpha')).getByRole('button', { name: 'I have read it' }));
    await confirm(it, 'alpha');
    await waitFor(() => expect(sentTo(it, 'project.archive')).toEqual([{ name: 'alpha' }]));
  });

  it('that cannot be read again on the yes are said to be so before anything is archived', async () => {
    const it = await onProjects(three());
    await it.user.click(button('Archive alpha'));
    await waitFor(() => expect(yes()).toBeEnabled());
    Object.assign(it.transport.script, counting(() => fails('internal', 'no')));
    await confirm(it, 'alpha');
    await waitFor(() => expect(question('alpha')).toHaveTextContent('How many open tasks it has could not be read.'));
    expect(question('alpha')).toHaveTextContent(again);
    expect(sentTo(it, 'project.archive')).toEqual([]);
  });

  it('are not asked of one store to archive the project of that name in another', async () => {
    const it = await onProjects(three());
    await it.user.click(button('Archive alpha'));
    await waitFor(() => expect(yes()).toBeEnabled());
    const answer = held({ groups: [{ project: 'alpha', count: 3, overdue: 1 }] });
    Object.assign(it.transport.script, counting(answer.reply));
    await confirm(it, 'alpha');
    act(() => it.store.fields.onStore({ connection: 'another' } as never, PROJECT_CAPABILITIES));
    await answer.release();
    expect(sentTo(it, 'project.archive')).toEqual([]);
  });
});

describe('a yes that is still being checked', () => {
  const COUNTS = { groups: [{ project: 'alpha', count: 3, overdue: 1 }] };

  /** Archive alpha confirmed, with the counts it is compared with not in yet. */
  async function checking(daemon = three()) {
    const it = await onProjects(daemon);
    await it.user.click(button('Archive alpha'));
    await waitFor(() => expect(within(question('alpha')).getByRole('button', { name: 'Archive' })).toBeEnabled());
    const answer = held(COUNTS);
    const reports = it.transport.script['report.summary'];
    it.transport.script['report.summary'] = (params: Record<string, unknown>) => (params['filter'] === 'status:done' ? { groups: [] } : answer.reply());
    await confirm(it, 'alpha');
    const release = async () => {
      it.transport.script['report.summary'] = reports!;
      await answer.release();
      await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
    };
    return { it, release };
  }

  it.each([
    ['Keep', (it: Harness) => it.user.click(within(question('alpha')).getByRole('button', { name: 'Keep' }))],
    ['Escape', (it: Harness) => it.user.keyboard('{Escape}')],
    ['another screen', () => act(async () => void (window.location.hash = '#/settings'))],
  ])('is taken back by %s', async (_, close) => {
    const { it, release } = await checking();
    await close(it);
    await release();
    expect(sentTo(it, 'project.archive')).toEqual([]);
    expect(it.store.getState().paneWrites).toEqual({});
  });

  it('does not hold for a default that was set since, before the list on screen says so', async () => {
    const daemon = three();
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'beta' }));
    const { it, release } = await checking(daemon);
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'alpha' }));
    await release();
    expect(sentTo(it, 'project.archive')).toEqual([]);
  });

  it('does not hold for a question that changed on screen since', async () => {
    const daemon = three();
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'beta' }));
    const { it, release } = await checking(daemon);
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'alpha' }));
    await elsewhere(it, 'use');
    expect(question('alpha')).toHaveTextContent('It is your default project');
    await release();
    expect(sentTo(it, 'project.archive')).toEqual([]);
    expect(within(question('alpha')).getByRole('button', { name: 'I have read it' })).toBeInTheDocument();
  });

  it('sends nothing for a project that was archived elsewhere meanwhile, and says so', async () => {
    const daemon = three();
    const { it, release } = await checking(daemon);
    daemon.projects = daemon.projects.map((each) => (each.name === 'alpha' ? { ...each, archived: true, default: false } : each));
    await elsewhere(it, 'archive');
    await release();
    expect(sentTo(it, 'project.archive')).toEqual([]);
    expect(await screen.findByText('alpha is archived already; it was not archived from here.')).toBeInTheDocument();
  });
});

describe('an answer that something newer overtook', () => {
  it('does not say that a project is the default when another one is by now', async () => {
    const daemon = three();
    daemon.projects = [...daemon.projects, project('gamma')];
    const answer = held({ name: 'beta', default: true, previous: 'alpha' });
    const it = await onProjects(daemon, { 'project.use': answer.reply });
    await it.user.click(button('Set default to beta'));
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'gamma' }));
    await elsewhere(it, 'use');
    await answer.release();
    await waitFor(() => expect(button('Set default to beta')).not.toHaveAttribute('aria-busy'));
    expect(row('gamma')).toHaveTextContent('default');
    expect(screen.queryByText(/now the default/)).toBeNull();
  });

  it('does not say that a project is archived when it is back, and lets the question go', async () => {
    const answer = held({ name: 'alpha', archived: true, default_cleared: true, open_tasks: 3, open_overdue: 1 });
    // The daemon has it in rotation: it was archived and put back before the answer came.
    const it = await onProjects(three(), { 'project.archive': answer.reply });
    await it.user.click(button('Archive alpha'));
    await confirm(it, 'alpha');
    await waitFor(() => expect(sentTo(it, 'project.archive')).toHaveLength(1));
    await answer.release();
    await waitFor(() => expect(screen.queryByRole('group', { name: 'Archive alpha' })).toBeNull());
    expect(row('alpha')).toBeInTheDocument();
    expect(screen.queryByText(/alpha archived/)).toBeNull();
  });

  it('does not say that a project is unarchived when it is archived again', async () => {
    const answer = held({ name: 'old', archived: false, open_tasks: 2 });
    const it = await onProjects(three(), { 'project.unarchive': answer.reply });
    await it.user.click(showArchived());
    await it.user.click(button('Unarchive old'));
    await answer.release();
    await waitFor(() => expect(button('Unarchive old')).not.toHaveAttribute('aria-busy'));
    expect(screen.queryByText(/old unarchived/)).toBeNull();
  });

  /** beta made the default, with the list that is read after it not in yet. */
  async function listHeld() {
    const daemon = three();
    daemon.projects = [...daemon.projects, project('gamma')];
    const it = await onProjects(daemon);
    const list = it.transport.script['project.list'] as (params: Record<string, unknown>) => unknown;
    const answer = held(null);
    it.transport.script['project.list'] = (params: Record<string, unknown>) => {
      const now = list(params);
      return answer.reply().then(() => now);
    };
    await it.user.click(button('Set default to beta'));
    await waitFor(() => expect(sentTo(it, 'project.use')).toHaveLength(1));
    it.transport.script['project.list'] = list;
    return { it, daemon, answer };
  }

  it('is not said on a list that a newer one overtook', async () => {
    const { it, daemon, answer } = await listHeld();
    daemon.projects = daemon.projects.map((each) => ({ ...each, default: each.name === 'gamma' }));
    await elsewhere(it, 'use');
    expect(row('gamma')).toHaveTextContent('default');
    await answer.release();
    await waitFor(() => expect(button('Set default to beta')).not.toHaveAttribute('aria-busy'));
    expect(screen.queryByText(/now the default/)).toBeNull();
  });

  it('is said when the newer list agrees', async () => {
    const { it, answer } = await listHeld();
    await elsewhere(it, 'use');
    await answer.release();
    expect(await screen.findByText('beta now the default, was alpha.')).toBeInTheDocument();
  });

  it('is not said when the list cannot be read after it: the screen says that instead', async () => {
    const it = await onProjects(three());
    it.transport.script['project.list'] = fails('internal', 'no');
    await it.user.click(button('Set default to beta'));
    expect(await screen.findByText('Could not load projects')).toBeInTheDocument();
    expect(screen.queryByText(/now the default/)).toBeNull();
  });
});

describe('archived projects', () => {
  it('are hidden and counted at first, and shown with their pill and a way back', async () => {
    const it = await onProjects(three());
    expect(row('old')).toBeNull();
    expect(showArchived()).toHaveAccessibleName('Show archived (1)');
    await it.user.click(showArchived());
    expect(within(row('old')!).getByText('archived')).toHaveClass('pill');
    expect(screen.queryByRole('button', { name: 'Set default to old' })).toBeNull();
    await it.user.click(button('Unarchive old'));
    expect(sentTo(it, 'project.unarchive')).toEqual([{ name: 'old' }]);
    expect(await screen.findByText('old unarchived. Its 2 open tasks count again in the working list, as their dates allow.')).toBeInTheDocument();
    await waitFor(() => expect(row('old')).not.toHaveTextContent('archived'));
    expect(row('old')).toHaveFocus();
  });

  it('are not offered where a project is chosen or counted', async () => {
    const it = await onProjects(three());
    expect(screen.getByRole('link', { name: /^Projects/ })).toHaveTextContent('2');
    await act(async () => void (window.location.hash = '#/memory'));
    expect(within(await screen.findByLabelText('Project')).queryByRole('option', { name: 'old' })).toBeNull();
    expect(it.store.getState().projects.data).toHaveLength(3);
  });

  it('are what is left when every project is archived, and the screen says where they are', async () => {
    const it = await onProjects(daemonOf(project('old', { archived: true })));
    expect(screen.getByText('Every project is archived')).toBeInTheDocument();
    await it.user.click(showArchived());
    expect(row('old')).toBeInTheDocument();
  });
});

describe('without a way to write', () => {
  it('offers no write that the daemon does not take', async () => {
    await onProjects(three(), { 'core.capabilities': SCRIPTED_CAPABILITIES });
    expect(row('alpha')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^(New project|Archive|Set default)/ })).toBeNull();
  });

  it('turns the writes off while offline', async () => {
    const it = await onProjects(three());
    await act(async () => void (await it.controller.stop()));
    for (const name of ['New project', 'Archive alpha', 'Set default to beta']) expect(button(name)).toBeDisabled();
  });

  it('gives the focus of a button that went off to its row', async () => {
    const it = await onProjects(three());
    act(() => button('Archive beta').focus());
    await act(async () => void (await it.controller.stop()));
    expect(row('beta')).toHaveFocus();
  });
});
