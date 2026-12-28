import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import type { ApiClient } from '../api/client';
import type { Capabilities } from '../api/envelope';
import { currentLayout } from '../shell/layout';
import { settle, SUMMARY } from '../test/harness';
import { held } from '../test/pane';
import { fails, taskList, taskRow } from '../test/scripted';
import { CAPABILITIES, decisions, Desk, elsewhere, grid, heading, openInbox, pane, row, select } from '../test/triage';

/** The triage inbox (#110): what it shows, and going through it by keyboard. */

const TITLES = ['Cache the tokens', 'Dark theme again', 'Rename the flag'];

const field = (name: string) => within(pane()).findByRole('textbox', { name });
const said = (text: string) => screen.findByText((_, el) => el?.getAttribute('role') === 'status' && el.textContent === text);

describe('the pane of a proposal', () => {
  const shown = () => screen.queryByRole('complementary', { name: 'Inspector' });
  const go = async (hash: string, title: string) => {
    act(() => void (window.location.hash = hash));
    await screen.findByRole('heading', { level: 1, name: title });
  };

  async function closedOnCharts() {
    const it = await openInbox(new Desk(TITLES), {}, '#/triage?sel=10');
    await heading('Cache the tokens');
    await go('#/charts', 'Charts');
    await act(() => it.store.selectTask(10));
    await it.user.click(screen.getByRole('button', { name: 'Close pane' }));
    expect(shown()).toBeNull();
  }

  it('is open again with Back from a chart with the same selection, where it was closed', async () => {
    await closedOnCharts();
    act(() => window.history.back());
    await screen.findByRole('heading', { level: 1, name: 'Triage' });
    expect(window.location.hash).toBe('#/triage?sel=10');
    await heading('Cache the tokens');
  });

  it('is not opened by what was selected in a chart when Triage has no selection', async () => {
    await closedOnCharts();
    await go('#/triage', 'Triage');
    await settle();
    expect(shown()).toBeNull();
    expect(currentLayout().inspectorOpen).toBe(false);
  });
});

describe('the inbox', () => {
  it('lists the proposals oldest first, with the tool that filed each and the task it was found on', async () => {
    await openInbox(new Desk(TITLES));
    await screen.findByText('Rename the flag');
    const rows = within(grid()).getAllByRole('row').slice(1);
    expect(rows.map((each) => each.querySelector('.cell-title')?.textContent)).toEqual(TITLES);
    expect(rows[0]).toHaveTextContent('claude-code');
    expect(within(rows[0]!).getByRole('link', { name: '#4 Add a dark theme' })).toHaveAttribute('href', '#/tasks?sel=4');
  });

  it('says what lands here when it is empty', async () => {
    await openInbox(new Desk([]));
    expect(await screen.findByText('No proposals to decide on')).toBeInTheDocument();
    expect(screen.getByText(/mcp\.add_status/).parentElement).toHaveTextContent(/mcp\.add_status = triage to have a task land here first when the agent that adds it gives no status/);
  });

  it('shows the daemon’s words when it cannot be read', async () => {
    await openInbox(new Desk(TITLES), { 'task.triage_list': fails('internal', 'disk full') });
    expect(await screen.findByText(/disk full/)).toBeInTheDocument();
  });

  it('is what the Triage view in the sidebar and the tile on the dashboard open', async () => {
    const it = await openInbox(new Desk(TITLES), {}, '#/dashboard');
    expect(await screen.findByRole('link', { name: /^Saved view Triage/ })).toHaveAttribute('href', '#/triage');
    await it.user.click(await screen.findByRole('button', { name: /Triage/ }));
    expect(await screen.findByRole('grid', { name: 'Proposals' })).toBeInTheDocument();
  });

  it('is a link, with its key, over the table that Triage in the picker on Tasks shows', async () => {
    const it = await openInbox(new Desk(TITLES), {}, '#/tasks');
    const picker = await screen.findByRole('combobox', { name: 'Saved view' });
    expect(screen.queryByRole('link', { name: 'triage inbox' })).toBeNull();
    await it.user.selectOptions(picker, 'triage');
    expect(window.location.hash).toBe('#/tasks?filter=status%3Atriage');
    expect(picker).toHaveFocus();
    expect(picker).toHaveAccessibleDescription(/Decide on these in the triage inbox/);
    const link = screen.getByRole('link', { name: 'triage inbox' });
    expect(link.parentElement).toHaveTextContent(/gi$/);
    await it.user.click(link);
    expect(await screen.findByRole('grid', { name: 'Proposals' })).toBeInTheDocument();
  });

  it('gives the sidebar its own count while it is open, before the summary is read again', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk);
    const link = (count: number) => screen.findByRole('link', { name: `Saved view Triage, ${count} tasks` });
    await link(3);
    desk.settle(11, 'accept');
    await elsewhere(it, 11, 'accept');
    await link(2);
  });

  describe('and the summary, whose count is in the sidebar on other screens', () => {
    const badge = () => screen.getByRole('link', { name: /^Saved view Triage/ });
    const says = (count: number) => waitFor(() => expect(badge()).toHaveAccessibleName(`Saved view Triage, ${count} tasks`));
    const go = async (hash: string, title: string) => {
      act(() => void (window.location.hash = hash));
      await screen.findByRole('heading', { level: 1, name: title });
      await settle();
    };
    /** The daemon's own count, but for a read by status that `hold` keeps. */
    const summaryOf = (desk: Desk, hold: () => unknown = () => undefined) => (params: Record<string, unknown>) => {
      const count = (desk.list() as { total: number }).total;
      return (params['group_by'] === 'status' && hold()) || { ...SUMMARY, groups: [{ status: 'triage', count, overdue: 0 }] };
    };

    it('keep the newer count when Triage is left before the summary is read again', async () => {
      const desk = new Desk(TITLES);
      const it = await openInbox(desk, { 'report.summary': summaryOf(desk) });
      await says(3);
      const late = held();
      it.transport.script['report.summary'] = summaryOf(desk, late.answer);
      desk.settle(11, 'accept');
      await elsewhere(it, 11, 'accept');
      await says(2);
      await waitFor(() => expect(late.waiting()).toBe(1));
      await go('#/projects', 'Projects');
      expect(badge()).toHaveAccessibleName('Saved view Triage, 2 tasks');
    });

    it('keep the newer count when Triage is opened before its list is read again', async () => {
      const desk = new Desk(TITLES);
      const it = await openInbox(desk, { 'report.summary': summaryOf(desk) });
      await says(3);
      await go('#/projects', 'Projects');
      desk.settle(11, 'accept');
      await elsewhere(it, 11, 'accept');
      await says(2);
      const late = held();
      it.transport.script['task.triage_list'] = late.answer;
      await go('#/triage', 'Triage');
      expect(late.waiting()).toBe(1);
      expect(badge()).toHaveAccessibleName('Saved view Triage, 2 tasks');
      await late.release(desk.list());
      await says(2);
    });
  });

  it('leaves out who filed a proposal and where it was found when nobody said', async () => {
    await openInbox(new Desk(TITLES));
    await screen.findByText('Cache the tokens');
    const cells = (title: string) => within(row(title)).getAllByRole('gridcell').map(({ textContent }) => textContent);
    expect(cells('Cache the tokens').slice(2, 4)).toEqual(['claude-code', '#4 Add a dark theme']);
    expect(cells('Dark theme again').slice(2, 4)).toEqual(['', '']);
  });

  it('goes through every proposal with one key each, the next one selected and focused', async () => {
    const it = await openInbox(new Desk(TITLES));
    await screen.findByText('Cache the tokens');
    await it.user.keyboard('j');
    expect(row('Cache the tokens')).toHaveFocus();
    for (const [at, title] of TITLES.entries()) {
      await heading(title);
      expect(row(title)).toHaveFocus();
      expect(row(title)).toHaveAttribute('aria-selected', 'true');
      await it.user.keyboard('y');
      await waitFor(() => expect(decisions(it)).toHaveLength(at + 1));
      await waitFor(() => expect(screen.queryByText(title, { selector: '.cell-title' })).toBeNull());
    }
    expect(decisions(it).map(({ ref, action }) => [ref, action])).toEqual([10, 11, 12].map((id) => [`uuid-${id}`, 'accept']));
    expect(await screen.findByText('No proposals to decide on')).toBeInTheDocument();
    expect(document.getElementById('main-content')).toHaveFocus();
    await said('Accepted #12.');
  });

  it('does not decide on the next one with a key that is still held down', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Cache the tokens');
    fireEvent.keyDown(row('Cache the tokens'), { key: 'y', repeat: true });
    await settle();
    expect(decisions(it)).toHaveLength(0);
  });

  it('declines with a reason, from the row and back to the row', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Dark theme again');
    await it.user.keyboard('x');
    expect(await field('Why not (optional)')).toHaveFocus();
    await it.user.keyboard('Not this year{Enter}');
    await heading('Rename the flag');
    expect(decisions(it)).toEqual([{ ref: 'uuid-11', action: 'decline', reason: 'Not this year', expected_rev: 3 }]);
    expect(row('Rename the flag')).toHaveFocus();
    await said('Declined #11.');
    expect(it.store.getState().paneText).toEqual({});
  });

  it('puts the focus back on the row when a decision is dropped', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Dark theme again');
    await it.user.keyboard('x{Escape}');
    expect(row('Dark theme again')).toHaveFocus();
    expect(decisions(it)).toHaveLength(0);
  });

  it('marks a duplicate of a task named by its number', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Dark theme again');
    await it.user.keyboard('u');
    await it.user.type(await field('The task it repeats'), '#4');
    await within(pane()).findByText('Add a dark theme');
    await it.user.keyboard('{Enter}');
    await heading('Rename the flag');
    expect(decisions(it)).toEqual([{ ref: 'uuid-11', action: 'duplicate', of: 'uuid-4', expected_rev: 3 }]);
    await said('Marked #11 a duplicate of #4.');
  });

  it('does not offer the proposal as what it is a duplicate of', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Dark theme again');
    await it.user.keyboard('u');
    await it.user.type(await field('The task it repeats'), '#11');
    expect(await within(pane()).findByText('#11 is this task itself.')).toBeInTheDocument();
    expect(within(pane()).queryByRole('list', { name: 'Matches' })).toBeNull();
    await it.user.keyboard('{Enter}');
    await settle();
    expect(decisions(it)).toHaveLength(0);
  });

  it('marks a duplicate of a task found by its title', async () => {
    const desk = new Desk(TITLES);
    const script = desk.script();
    const list = script['task.list'] as (params: Record<string, unknown>) => unknown;
    const it = await openInbox(desk, {
      'task.list': (params: Record<string, unknown>) => (params['filter'] === 'title:dark' ? taskList([taskRow({ short_id: 4, title: 'Add a dark theme' })]) : list(params)),
    });
    await select(it, 'Dark theme again');
    await it.user.keyboard('u');
    await it.user.type(await field('The task it repeats'), 'dark');
    await it.user.click(await within(pane()).findByRole('button', { name: '#4 Add a dark theme' }));
    await heading('Rename the flag');
    expect(decisions(it)[0]).toMatchObject({ action: 'duplicate', of: 'uuid-4' });
  });
});

describe('a proposal and somebody else', () => {
  it('says that one was handled already, by the push of it, and moves on from there', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    desk.settle(11, 'accept');
    await elsewhere(it, 11, 'accept');
    expect(await within(pane()).findByText('#11 was accepted already, and is pending now.')).toBeInTheDocument();
    expect(row('Rename the flag')).toHaveFocus();
    expect(row('Rename the flag')).toHaveAttribute('aria-selected', 'false');
    await it.user.keyboard('y');
    expect(decisions(it)).toHaveLength(0);
    await it.user.click(within(pane()).getByRole('button', { name: 'Next proposal' }));
    await heading('Rename the flag');
  });

  it('says so instead of the refusal when the decision came too late, and keeps the reason', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    await it.user.keyboard('x');
    await it.user.type(await field('Why not (optional)'), 'Not this year');
    desk.settle(11, 'decline');
    await it.user.keyboard('{Enter}');
    expect(await within(pane()).findByText('#11 was declined already, and is cancelled now.')).toBeInTheDocument();
    expect(screen.queryByText(/is cancelled, not in triage|is at rev/)).toBeNull();
    const left = within(pane()).getByRole('group', { name: /^Unsent text: a reason to decline/ });
    expect(left).toHaveTextContent('Not this year');
  });

  it('decides nothing on a proposal that changed while it was read, and says so', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    desk.change(11, { title: 'Delete the store' });
    await it.user.keyboard('y');
    expect(await within(pane()).findByText(/It changed while you were reading/)).toBeInTheDocument();
    await heading('Delete the store');
    expect(desk.tasks.get(11)!.status).toBe('triage');
  });

  it('keeps the reason when the decline fails', async () => {
    const it = await openInbox(new Desk(TITLES), { 'task.triage': fails('internal', 'disk full') });
    await select(it, 'Dark theme again');
    await it.user.keyboard('x');
    await it.user.type(await field('Why not (optional)'), 'Not this year{Enter}');
    expect(await within(pane()).findByText(/disk full/)).toBeInTheDocument();
    expect(await field('Why not (optional)')).toHaveValue('Not this year');
  });

  it('stays where the reader went while the answer was on its way', async () => {
    const desk = new Desk(TITLES);
    const answers = held();
    const it = await openInbox(desk, { 'task.triage': answers.answer });
    await select(it, 'Cache the tokens');
    await it.user.keyboard('y');
    await waitFor(() => expect(answers.waiting()).toBe(1));
    await it.user.keyboard('jj');
    await heading('Rename the flag');
    desk.settle(10, 'accept');
    await answers.release({ short_id: 10 });
    await said('Accepted #10.');
    await heading('Rename the flag');
    expect(row('Rename the flag')).toHaveFocus();
  });

  it('says a refusal of a proposal the reader has left', async () => {
    const answers = held();
    const it = await openInbox(new Desk(TITLES), { 'task.triage': answers.answer });
    await select(it, 'Cache the tokens');
    await it.user.keyboard('y');
    await waitFor(() => expect(answers.waiting()).toBe(1));
    await it.user.keyboard('j');
    await heading('Dark theme again');
    await answers.release(fails('internal', 'disk full'));
    await said('#10 was not accepted: disk full');
  });

  it('selects nothing in another store that was opened while the list was read again', async () => {
    const desk = new Desk(TITLES);
    const lists = held();
    const it = await openInbox(desk);
    await select(it, 'Cache the tokens');
    it.transport.script['task.triage_list'] = lists.answer;
    await it.user.keyboard('y');
    await waitFor(() => expect(lists.waiting()).toBe(1));
    it.transport.script['task.triage_list'] = desk.list;
    act(() => it.store.fields.onStore({ connection: 99 } as unknown as ApiClient, { ...CAPABILITIES, store: '/b/tasks.db', store_id: 'b' } as Capabilities));
    await lists.release(desk.list());
    expect(it.store.getState().triageSaid).toBeNull();
    expect(window.location.hash).toBe('#/triage?sel=10');
  });

  it('sends one decision at a time for a proposal', async () => {
    const answers = held();
    const it = await openInbox(new Desk(TITLES), { 'task.triage': answers.answer });
    await select(it, 'Dark theme again');
    await it.user.keyboard('u');
    await it.user.type(await field('The task it repeats'), '#4');
    await within(pane()).findByText('Add a dark theme');
    await it.user.click(within(pane()).getByRole('button', { name: 'Accept' }));
    await waitFor(() => expect(answers.waiting()).toBe(1));
    await it.user.type(await field('The task it repeats'), '{Enter}');
    expect(await within(pane()).findByText('Another decision on it is being saved.')).toBeInTheDocument();
    expect(decisions(it).map(({ action }) => action)).toEqual(['accept']);
  });

  it('does not say what was decided again on the way back to the screen', async () => {
    const it = await openInbox(new Desk(TITLES));
    await select(it, 'Cache the tokens');
    await it.user.keyboard('y');
    await said('Accepted #10.');
    act(() => void (window.location.hash = '#/settings'));
    await waitFor(() => expect(screen.queryByRole('grid', { name: 'Proposals' })).toBeNull());
    act(() => void (window.location.hash = '#/triage'));
    await waitFor(() => expect(grid()).toBeInTheDocument());
    expect(screen.queryByText('Accepted #10.')).toBeNull();
  });

  it('shows what was filed elsewhere, with the focus where it was', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    desk.file(13, 'Filed just now');
    await elsewhere(it, 13, 'add');
    await screen.findByText('Filed just now');
    expect(row('Dark theme again')).toHaveFocus();
  });
});

describe('a proposal on Tasks', () => {
  it('has the same decisions in its pane, in place of a start the daemon refuses', async () => {
    const it = await openInbox(new Desk(TITLES), {}, '#/tasks?sel=11');
    await it.user.keyboard('i');
    await heading('Dark theme again');
    expect(within(pane()).queryByRole('button', { name: /Start/ })).toBeNull();
    await it.user.click(within(pane()).getByRole('button', { name: 'Accept' }));
    expect(await within(pane()).findByRole('button', { name: /Start #11/ })).toBeInTheDocument();
    expect(window.location.hash).toBe('#/tasks?sel=11');
  });
});
