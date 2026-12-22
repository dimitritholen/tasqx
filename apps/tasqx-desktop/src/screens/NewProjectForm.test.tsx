import { act, screen, waitFor } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { button, daemonOf, held, onProjects, row, sentTo, three } from '../test/projects';
import { fails, project } from '../test/scripted';

/** Creating a project from the Projects screen (#106). */

describe('a new project', () => {
  async function form(it: Harness, name: string, description = ''): Promise<void> {
    await it.user.click(button('New project'));
    expect(screen.getByLabelText('Name')).toHaveFocus();
    if (name !== '') await it.user.type(screen.getByLabelText('Name'), name);
    if (description !== '') await it.user.type(screen.getByLabelText('Description'), description);
  }

  it('is made with a name and a description, says what became of the default, and gives the focus back', async () => {
    const it = await onProjects(three());
    await form(it, 'gamma', 'The third{Enter}');
    expect(sentTo(it, 'project.create')).toEqual([{ name: 'gamma', description: 'The third' }]);
    expect(await screen.findByText('gamma created, default stays alpha.')).toHaveAttribute('role', 'status');
    await waitFor(() => expect(row('gamma')).toHaveTextContent('The third'));
    expect(screen.queryByLabelText('Name')).toBeNull();
    expect(button('New project')).toHaveFocus();
  });

  it('that is the first one says that it is the default', async () => {
    const it = await onProjects(daemonOf());
    await form(it, 'first{Enter}');
    expect(sentTo(it, 'project.create')).toEqual([{ name: 'first' }]);
    expect(await screen.findByText('first created, now your default project.')).toBeInTheDocument();
  });

  it('with a name that is taken shows the reason of the engine at the field, and keeps what was typed', async () => {
    const it = await onProjects(three(), { 'project.create': fails('conflict', 'project already exists: alpha') });
    await form(it, 'alpha', 'Again');
    await it.user.click(button('Create project'));
    const name = screen.getByLabelText('Name');
    await waitFor(() => expect(name).toHaveAccessibleDescription(/project already exists: alpha/));
    expect(name).toBeInvalid();
    expect(name).toHaveFocus();
    expect(name).toHaveValue('alpha');
    expect(screen.getByLabelText('Description')).toHaveValue('Again');
  });

  it('without a name is refused by the engine too, at the field', async () => {
    const it = await onProjects(three(), { 'project.create': fails('bad_request', 'missing or empty required field: name') });
    await form(it, '  {Enter}');
    await waitFor(() => expect(screen.getByLabelText('Name')).toHaveAccessibleDescription(/missing or empty required field: name/));
  });

  it('that fails for another reason says so under the form, not at the name', async () => {
    const it = await onProjects(three(), { 'project.create': fails('internal', 'disk full') });
    await form(it, 'gamma{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent('disk full');
    expect(screen.getByLabelText('Name')).toBeValid();
    expect(screen.getByLabelText('Name')).toHaveValue('gamma');
  });

  it('keeps what is typed while the one before it is on its way', async () => {
    const answer = held({ id: 'x', name: 'gamma', default: false, current_default: 'alpha' });
    const daemon = three();
    const it = await onProjects(daemon, { 'project.create': answer.reply });
    await form(it, 'gamma{Enter}');
    daemon.projects = [...daemon.projects, project('gamma')];
    await it.user.clear(screen.getByLabelText('Name'));
    await it.user.type(screen.getByLabelText('Name'), 'delta');
    await answer.release();
    expect(await screen.findByText('gamma created, default stays alpha.')).toBeInTheDocument();
    expect(screen.getByLabelText('Name')).toHaveValue('delta');
    expect(screen.getByLabelText('Name')).toHaveFocus();
  });

  it('refused late is no fault of the name that was typed since', async () => {
    const answer = held(null);
    const it = await onProjects(three(), { 'project.create': () => answer.reply().then(() => fails('conflict', 'project already exists: taken')) });
    await form(it, 'taken{Enter}');
    const name = screen.getByLabelText('Name');
    await it.user.clear(name);
    await it.user.type(name, 'delta');
    await it.user.click(screen.getByLabelText('Description'));
    await answer.release();
    expect(await screen.findByRole('alert')).toHaveTextContent(/“taken” was not created\.\s*conflict project already exists: taken/);
    expect(name).toBeValid();
    expect(name).not.toHaveAccessibleDescription();
    expect(screen.getByLabelText('Description')).toHaveFocus();
  });

  it('refused at the name is valid again once another name is typed', async () => {
    const it = await onProjects(three(), { 'project.create': fails('conflict', 'project already exists: alpha') });
    await form(it, 'alpha{Enter}');
    const name = screen.getByLabelText('Name');
    await waitFor(() => expect(name).toBeInvalid());
    await it.user.type(name, '2');
    expect(name).toBeValid();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('closes on Escape, with the focus on its button, and has the text when it is opened again', async () => {
    const it = await onProjects(three());
    await form(it, 'half', 'a thought');
    await it.user.keyboard('{Escape}');
    expect(screen.queryByLabelText('Name')).toBeNull();
    expect(button('New project')).toHaveFocus();
    await it.user.keyboard('{Enter}');
    expect(screen.getByLabelText('Name')).toHaveValue('half');
    expect(screen.getByLabelText('Name')).toHaveFocus();
    expect(screen.getByLabelText('Description')).toHaveValue('a thought');
  });

  it('half typed is there again after another screen, and Cancel lets it go', async () => {
    const it = await onProjects(three());
    await form(it, 'half');
    await act(async () => void (window.location.hash = '#/settings'));
    await act(async () => void (window.location.hash = '#/projects'));
    expect(await screen.findByLabelText('Name')).toHaveValue('half');
    expect(screen.getByLabelText('Name')).not.toHaveFocus();
    await it.user.click(button('Cancel'));
    await it.user.click(button('New project'));
    expect(screen.getByLabelText('Name')).toHaveValue('');
  });

  it('does not take the focus back from where the reader went', async () => {
    const answer = held({ id: 'x', name: 'gamma', default: false, current_default: 'alpha' });
    const it = await onProjects(three(), { 'project.create': answer.reply });
    await form(it, 'gamma{Enter}');
    act(() => row('beta')!.focus());
    await answer.release();
    await waitFor(() => expect(screen.queryByLabelText('Name')).toBeNull());
    expect(row('beta')).toHaveFocus();
  });
});
