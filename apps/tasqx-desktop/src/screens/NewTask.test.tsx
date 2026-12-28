import { screen, waitFor, within } from '@testing-library/react';

import { calls, daemon, open, pane } from '../test/pane';
import { fails, project, taskDetail, taskList, taskRow } from '../test/scripted';

/** Making a task from the New task form (#694), blank or from the filter in use. */

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });
const PROJECTS = { count: 2, store_empty: false, projects: [project('tasqx', { default: true }), project('other')] };

describe('new task', () => {
  it('creates a task and opens it', async () => {
    const { script, server } = daemon({
      'project.list': PROJECTS,
      'task.add': () => {
        server.task = taskDetail({ short_id: 61, title: 'Write the release notes', priority: 'H', project: 'other' });
        return { short_id: 61, id: 'uuid-61', title: 'Write the release notes', status: 'pending', project: 'other' };
      },
      'task.get': () => server.task,
    });
    const it = await open(script, '#/tasks');

    await it.user.click(screen.getByRole('button', { name: 'New task' }));
    const create = screen.getByRole('form', { name: 'New task' });
    await it.user.type(within(create).getByLabelText('Title'), 'Write the release notes');
    await it.user.selectOptions(within(create).getByLabelText('Project'), 'other');
    await it.user.selectOptions(within(create).getByLabelText('Priority'), 'H');
    await it.user.click(within(create).getByRole('button', { name: 'Create' }));

    await waitFor(() => expect(window.location.hash).toContain('sel=61'));
    expect(calls(it, 'task.add')[0]).toEqual({
      title: 'Write the release notes',
      project: 'other',
      priority: 'H',
    });
    expect(screen.queryByRole('form', { name: 'New task' })).toBeNull();
    expect(await within(pane()).findByRole('heading', { name: 'Write the release notes' })).toBeInTheDocument();
  });

  it('from a filter that matches nothing, offers a task in its project and tags, and only those (D307)', async () => {
    const { script, server } = daemon({
      'project.list': PROJECTS,
      'task.list': (params: Record<string, unknown>) =>
        params['filter'] === '@working project:other +a11y due.before:today'
          ? taskList([], { total: 0, store_empty: false })
          : PAGE,
      'task.add': () => {
        server.task = taskDetail({ short_id: 62, title: 'Label the buttons', project: 'other', tags: ['a11y'] });
        return { short_id: 62, id: 'uuid-62', title: 'Label the buttons', status: 'pending', project: 'other' };
      },
      'task.get': () => server.task,
    });
    const it = await open(script, '#/tasks?filter=%40working%20project%3Aother%20%2Ba11y%20due.before%3Atoday');

    const nomatch = (await screen.findByText('No task matches this filter')).closest('.empty-state') as HTMLElement;
    await it.user.click(within(nomatch).getByRole('button', { name: 'New task in other, +a11y' }));
    expect(nomatch).toHaveTextContent('New task prefills only project and tags from the filter; never dates, status or priority.');
    const create = screen.getByRole('form', { name: 'New task' });
    expect(within(create).getByLabelText('Project')).toHaveValue('other');
    expect(within(create).getByLabelText('Tags')).toHaveValue('+a11y');
    expect(within(create).getByLabelText('Due')).toHaveValue('');
    await it.user.type(within(create).getByLabelText('Title'), 'Label the buttons');
    await it.user.click(within(create).getByRole('button', { name: 'Create' }));

    await waitFor(() => expect(it.transport.countOf('task.add')).toBe(1));
    expect(calls(it, 'task.add')[0]).toEqual({
      title: 'Label the buttons',
      project: 'other',
      tags: ['a11y'],
    });
  });

  it('from a quoted project filter that matches nothing, offers a blank task and says why (D307)', async () => {
    // Codex review round 2, finding 4: project:"Home Renovation" prefilled
    // the project "Home.
    const filter = 'project:"Home Renovation" +a11y';
    const { script } = daemon({
      'task.list': (params: Record<string, unknown>) =>
        params['filter'] === filter ? taskList([], { total: 0, store_empty: false }) : PAGE,
    });
    const it = await open(script, `#/tasks?filter=${encodeURIComponent(filter)}`);

    const nomatch = (await screen.findByText('No task matches this filter')).closest('.empty-state') as HTMLElement;
    expect(nomatch).toHaveTextContent('This filter has quotes, a group or or, so a new task starts blank.');
    await it.user.click(within(nomatch).getByRole('button', { name: 'New task' }));
    const create = screen.getByRole('form', { name: 'New task' });
    expect(within(create).getByLabelText('Project')).toHaveValue('');
    expect(within(create).getByLabelText('Tags')).toHaveValue('');
  });

  it('keeps what was typed when the daemon refuses it', async () => {
    const { script } = daemon({ 'task.add': fails('bad_request', 'unrecognised date expression "soon"') });
    const it = await open(script, '#/tasks');

    await it.user.click(screen.getByRole('button', { name: 'New task' }));
    const create = screen.getByRole('form', { name: 'New task' });
    await it.user.type(within(create).getByLabelText('Title'), 'Something');
    await it.user.type(within(create).getByLabelText('Due'), 'soon');
    await it.user.click(within(create).getByRole('button', { name: 'Create' }));

    expect(await within(create).findByRole('alert')).toHaveTextContent('unrecognised date expression "soon"');
    expect(within(create).getByLabelText('Title')).toHaveValue('Something');
  });
});
