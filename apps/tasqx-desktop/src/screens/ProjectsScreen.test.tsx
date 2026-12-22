import { screen, waitFor, within } from '@testing-library/react';

import { PAGE } from '../test/dashboard';
import { baselineScript, harness, live, mount, SUMMARY } from '../test/harness';
import { project } from '../test/scripted';

describe('ProjectsScreen', () => {
  const PROJECTS = {
    count: 2,
    store_empty: false,
    projects: [
      project('tasqx', { description: 'the task manager', default: true }),
      project('old', { archived: true }),
    ],
  };

  it('lists the projects and walks into Tasks filtered by one', async () => {
    const it = await live(baselineScript(PAGE, { 'project.list': PROJECTS }), '#/projects');

    await it.user.click(screen.getByRole('checkbox', { name: /^Show archived/ }));
    const rows = screen.getAllByRole('button', { name: /^(tasqx|old)/ });
    expect(rows[0]).toHaveTextContent('the task manager');
    expect(rows[0]).toHaveTextContent('default');
    expect(within(rows[1] as HTMLElement).getByText('archived')).toHaveClass('pill');

    await it.user.click(rows[0] as HTMLElement);
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?filter=project%3Atasqx'));
  });

  it('shows each project’s open and done counts from report.summary grouped by project', async () => {
    const byProject = (params: Record<string, unknown>) =>
      params['group_by'] === 'project'
        ? {
            ...SUMMARY,
            groups: params['filter'] === 'status:done' ? [{ project: 'tasqx', count: 2 }] : [{ project: 'tasqx', count: 7 }],
          }
        : SUMMARY;
    const it = await live(baselineScript(PAGE, { 'project.list': PROJECTS, 'report.summary': byProject }), '#/projects');
    await it.user.click(screen.getByRole('checkbox', { name: /^Show archived/ }));

    await waitFor(() => expect(screen.getByRole('button', { name: /^tasqx/ })).toHaveTextContent('5 open'));
    expect(screen.getByRole('button', { name: /^tasqx/ })).toHaveTextContent('2 done');
    expect(screen.getByRole('button', { name: /^old/ })).toHaveTextContent('0 open');
  });

  it('says it is not connected rather than that there are no projects', () => {
    mount(harness(baselineScript(PAGE), '#/projects'));
    expect(screen.getByText('Connect to the tasqx daemon to list projects.')).toBeInTheDocument();
  });
});
