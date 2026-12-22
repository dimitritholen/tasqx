import { act, waitFor, within } from '@testing-library/react';

import { held } from '../test/pane';
import type { Harness } from '../test/harness';
import { fails } from '../test/scripted';
import { decisions, Desk, elsewhere, heading, openInbox, pane, select } from '../test/triage';

/** An open form decides on the revision it was opened on, until its reader says they read the newer one (#110, D353). */

const TITLES = ['Cache the tokens', 'Dark theme again', 'Rename the flag'];
const CHANGED = 'It changed while you were reading. This is how it is now.';
const field = (name: string) => within(pane()).findByRole('textbox', { name });
const reason = () => field('Why not (optional)');
const target = () => field('The task it repeats');
const button = (name: string) => within(pane()).queryByRole('button', { name });
const form = (name: string) => within(within(pane()).getByRole('form', { name }));

async function change(it: Harness, desk: Desk, priority: 'H' | 'L' = 'H'): Promise<void> {
  desk.change(11, { priority });
  await elsewhere(it, 11, 'modify');
}

/** #11 is open, with `key` pressed on it. */
async function opened(key: string, overrides = {}): Promise<{ it: Harness; desk: Desk }> {
  const desk = new Desk(TITLES);
  const it = await openInbox(desk, overrides);
  await select(it, 'Dark theme again');
  await it.user.keyboard(key);
  return { it, desk };
}

describe('a proposal that changes under an open form', () => {
  it('is not declined until the reader has read it, and then on the new revision', async () => {
    const { it, desk } = await opened('x');
    await it.user.type(await reason(), 'Not this year');
    await change(it, desk);
    expect(await form('Decline #11').findByRole('alert')).toHaveTextContent(CHANGED);
    expect(await reason()).toHaveValue('Not this year');
    expect(await reason()).toHaveFocus();
    await it.user.keyboard('{Enter}{Enter}');
    expect(decisions(it)).toHaveLength(0);
    await it.user.tab();
    expect(button('I have read it')).toHaveFocus();
    await it.user.keyboard('{Enter}');
    expect(form('Decline #11').queryByRole('alert')).toBeNull();
    expect(await reason()).toHaveFocus();
    expect(decisions(it)).toHaveLength(0);
    await it.user.keyboard('{Enter}');
    await heading('Rename the flag');
    expect(decisions(it)).toMatchObject([{ action: 'decline', reason: 'Not this year', expected_rev: 4 }]);
  });

  it('asks again for every change after that', async () => {
    const { it, desk } = await opened('x');
    for (const priority of ['H', 'L'] as const) {
      await change(it, desk, priority);
      await waitFor(() => expect(button('I have read it')).toBeInTheDocument());
      await it.user.click(button('I have read it')!);
      expect(button('I have read it')).toBeNull();
    }
    await it.user.keyboard('{Enter}');
    await heading('Rename the flag');
    expect(decisions(it)).toMatchObject([{ expected_rev: 5 }]);
  });

  it('is not marked a duplicate by a number or by a match', async () => {
    const { it, desk } = await opened('u');
    await it.user.type(await target(), '#4');
    await within(pane()).findByText('Add a dark theme');
    await change(it, desk);
    expect(await form('Mark #11 a duplicate').findByRole('alert')).toHaveTextContent(CHANGED);
    expect(await target()).toHaveFocus();
    await it.user.keyboard('{Enter}');
    await it.user.click(within(pane()).getByRole('button', { name: /Add a dark theme/ }));
    expect(decisions(it)).toHaveLength(0);
    await it.user.click(button('I have read it')!);
    await it.user.keyboard('{Enter}');
    await heading('Rename the flag');
    expect(decisions(it)).toMatchObject([{ action: 'duplicate', expected_rev: 4 }]);
  });

  it('is not accepted past the form either, nor by opening the other one', async () => {
    const { it, desk } = await opened('x');
    await change(it, desk);
    await waitFor(() => expect(button('I have read it')).toBeInTheDocument());
    await it.user.click(button('Accept')!);
    expect(await within(pane()).findByText(/so nothing was decided/)).toBeInTheDocument();
    await it.user.click(button('Duplicate')!);
    expect(await form('Mark #11 a duplicate').findByRole('alert')).toHaveTextContent(CHANGED);
    expect(decisions(it)).toHaveLength(0);
    await it.user.click(button('I have read it')!);
    expect(within(pane()).queryByText(/so nothing was decided/)).toBeNull();
    await it.user.click(button('Accept')!);
    await heading('Rename the flag');
    expect(decisions(it)).toMatchObject([{ action: 'accept', expected_rev: 4 }]);
  });

  it('says so of a reason that was typed before it changed and is found again', async () => {
    const { it, desk } = await opened('x');
    await it.user.type(await reason(), 'Not this year');
    await select(it, 'Rename the flag');
    desk.change(11, { priority: 'H' });
    await select(it, 'Dark theme again');
    expect(await reason()).toHaveValue('Not this year');
    expect(await form('Decline #11').findByRole('alert')).toHaveTextContent(CHANGED);
  });

  it('says nothing of it while the decision itself is out', async () => {
    const answers = held();
    const { it, desk } = await opened('x', { 'task.triage': answers.answer });
    await it.user.type(await reason(), 'Not this year{Enter}');
    await waitFor(() => expect(answers.waiting()).toBe(1));
    await change(it, desk);
    await act(() => new Promise((done) => setTimeout(done, 400)));
    expect(button('I have read it')).toBeNull();
    await answers.release(fails('conflict', '#11 is at rev 4'));
    expect(await form('Decline #11').findByRole('alert')).toHaveTextContent(CHANGED);
    expect(decisions(it)).toHaveLength(1);
  });
});

describe('a duplicate that is refused', () => {
  it('is said at the field, which has the focus again', async () => {
    const { it } = await opened('u', { 'task.triage': fails('conflict', '#11 is claimed by agent-review') });
    await it.user.type(await target(), '#4');
    await it.user.click(await within(pane()).findByRole('button', { name: /Add a dark theme/ }));
    const alert = await form('Mark #11 a duplicate').findByRole('alert');
    expect(alert).toHaveTextContent('#11 is claimed by agent-review');
    await waitFor(async () => expect(await target()).toHaveFocus());
    const list = form('Mark #11 a duplicate').getByRole('list', { name: 'Matches' });
    expect(alert.compareDocumentPosition(list)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  });
});
