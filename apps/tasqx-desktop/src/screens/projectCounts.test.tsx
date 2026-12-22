import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { button, confirm, held, onProjects, question, row, sentTo, three } from '../test/projects';
import { fails, PROJECT_CAPABILITIES } from '../test/scripted';
import { COUNT_LIMIT_MS } from './projectCounts';

/** The open tasks of a project, counted for its row and again before it is archived (#106). */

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

  it.each([
    ['fails', () => fails('internal', 'no')],
    ['never comes', () => new Promise(() => {})],
  ])('that cannot be read are no yes to a project list that %s after it', async (_, list) => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const it = await onProjects(three(), counting(() => fails('internal', 'no')));
      const listed = it.transport.script['project.list']!;
      fireEvent.click(button('Archive beta'));
      it.transport.script['project.list'] = list;
      const beta = question('beta');
      fireEvent.click(within(beta).getByRole('button', { name: 'Archive' }));
      await act(() => vi.advanceTimersByTimeAsync(COUNT_LIMIT_MS + 100));
      expect(sentTo(it, 'project.archive')).toEqual([]);
      expect(within(beta).getByRole('alert')).toHaveTextContent('the project could not be read again; nothing was archived');
      // The question stays, and the same yes goes through once the list is there.
      it.transport.script['project.list'] = listed;
      fireEvent.click(within(beta).getByRole('button', { name: 'Archive' }));
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(sentTo(it, 'project.archive')).toEqual([{ name: 'beta' }]);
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

  it('that were read behind the question since are not replaced by the older ones it compared', async () => {
    const daemon = three();
    const it = await onProjects(daemon);
    await it.user.click(button('Archive alpha'));
    await waitFor(() => expect(yes()).toBeEnabled());
    daemon.open['alpha'] = { count: 4, overdue: 1 };
    const listed = it.transport.script['project.list'] as (params: Record<string, unknown>) => unknown;
    const list = held(null);
    it.transport.script['project.list'] = (params: Record<string, unknown>) => list.reply().then(() => listed(params));
    await confirm(it, 'alpha');
    // The counts are compared at four, and the check waits for the projects. A read sent after that is still out when they come.
    daemon.open['alpha'] = { count: 5, overdue: 1 };
    const counted = it.transport.script['report.summary'] as (params: Record<string, unknown>) => unknown;
    const later = held(null);
    it.transport.script['report.summary'] = (params: Record<string, unknown>) => later.reply().then(() => counted(params));
    act(() => it.store.reads.stale('reports'));
    await list.release();
    await waitFor(() => expect(it.store.getState().comparing).toEqual({}));
    await later.release();
    await act(() => it.store.reads.settled('project-counts'));
    expect(question('alpha')).toHaveTextContent(again);
    expect(row('alpha')).toHaveTextContent('5 open');
    expect(question('alpha')).toHaveTextContent('5 open tasks left in it');
    expect(sentTo(it, 'project.archive')).toEqual([]);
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
