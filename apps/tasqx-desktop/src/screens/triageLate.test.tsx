import { within } from '@testing-library/react';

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
    expect(await within(pane()).findByText(CHANGED)).toBeInTheDocument();
    expect(await reason()).toHaveValue('Not this year');
    expect(decisions(it)).toHaveLength(1);
  });
});
