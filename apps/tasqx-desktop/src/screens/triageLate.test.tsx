import { act, screen, waitFor, within } from '@testing-library/react';

import { held } from '../test/pane';
import { fails } from '../test/scripted';
import { decisions, Desk, heading, openInbox, pane, select } from '../test/triage';

/** A decision on a proposal that changed, or was handled, while the reader was at it (#110, D353). */

const TITLES = ['Cache the tokens', 'Dark theme again', 'Rename the flag'];
const note = (body: string) => ({ id: 'note-1', body, created: '2026-09-01T09:00:00.000Z' });
const reason = () => within(pane()).findByRole('textbox', { name: 'Why not (optional)' });
const CHANGED = /It changed while you were reading, so nothing was decided/;

describe('a proposal that changed', () => {
  function withNote(): Desk {
    const desk = new Desk(TITLES);
    desk.change(11, { annotations: [note('Proceed as intended')], annotations_total: 1 });
    return desk;
  }
  const edit = (desk: Desk) => desk.change(11, { annotations: [note('Stop, decision changed')] });

  it('is not accepted on a newer revision, whatever changed, and is decided on again by the reader', async () => {
    const desk = withNote();
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    edit(desk);
    await it.user.keyboard('y');
    expect(await within(pane()).findByText(CHANGED)).toBeInTheDocument();
    expect(await within(pane()).findByText('Stop, decision changed')).toBeInTheDocument();
    expect(decisions(it)).toHaveLength(1);
    expect(desk.tasks.get(11)!.status).toBe('triage');
    await it.user.keyboard('y');
    await heading('Rename the flag');
    expect(decisions(it).map((sent) => sent['expected_rev'])).toEqual([4, 5]);
  });

  it('keeps the reason of a decline that was refused for it', async () => {
    const desk = withNote();
    const it = await openInbox(desk);
    await select(it, 'Dark theme again');
    await it.user.keyboard('x');
    await it.user.type(await reason(), 'Not this year');
    edit(desk);
    await it.user.keyboard('{Enter}');
    expect(await within(pane()).findByText('It changed while you were reading. This is how it is now.')).toBeInTheDocument();
    expect(await reason()).toHaveValue('Not this year');
    expect(decisions(it)).toHaveLength(1);
  });
});

describe('a decision that lost the race', () => {
  const refused = fails('conflict', '#11 is pending, not in triage');

  it('on Tasks says how a proposal was handled that was to be declined, and keeps the reason', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk, {}, '#/tasks?sel=11');
    await it.user.keyboard('i');
    await heading('Dark theme again');
    await it.user.click(within(pane()).getByRole('button', { name: 'Decline' }));
    await it.user.type(await reason(), 'Not this year');
    desk.settle(11, 'accept');
    await it.user.keyboard('{Enter}');
    expect(await within(pane()).findByText('#11 was accepted already, and is pending now.')).toBeInTheDocument();
    expect(within(pane()).getByRole('group', { name: /^Unsent text: a reason to decline/ })).toHaveTextContent('Not this year');
    expect(screen.queryByText(/is at rev|was not declined/)).toBeNull();
  });

  it('on Tasks says so of a duplicate too', async () => {
    const desk = new Desk(TITLES);
    const it = await openInbox(desk, {}, '#/tasks?sel=11');
    await it.user.keyboard('i');
    await heading('Dark theme again');
    await it.user.click(within(pane()).getByRole('button', { name: 'Duplicate' }));
    await it.user.type(await within(pane()).findByRole('textbox', { name: 'The task it repeats' }), '#4');
    await within(pane()).findByText('Add a dark theme');
    desk.settle(11, 'decline');
    await it.user.keyboard('{Enter}');
    expect(await within(pane()).findByText('#11 was declined already, and is cancelled now.')).toBeInTheDocument();
  });

  it('says how it was handled when the reader has left it', async () => {
    const desk = new Desk(TITLES);
    const answers = held();
    const it = await openInbox(desk, { 'task.triage': answers.answer });
    await select(it, 'Dark theme again');
    await it.user.keyboard('x');
    await it.user.type(await reason(), 'Not this year{Enter}');
    await waitFor(() => expect(answers.waiting()).toBe(1));
    act(() => void (window.location.hash = '#/triage?sel=12'));
    await heading('Rename the flag');
    desk.settle(11, 'accept');
    await answers.release(refused);
    expect(await screen.findByText('#11 was not declined: #11 was accepted already, and is pending now.')).toBeInTheDocument();
  });
});
