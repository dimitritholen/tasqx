import { waitFor, within } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { fails } from '../test/scripted';
import { Desk, openInbox, pane, select } from '../test/triage';

/** What an open form of a decision says, and where (#110, D353). */

const TITLES = ['Cache the tokens', 'Dark theme again', 'Rename the flag'];
const field = (name: string) => within(pane()).findByRole('textbox', { name });
const target = () => field('The task it repeats');
const form = (name: string) => within(within(pane()).getByRole('form', { name }));

/** #11 is open, with `key` pressed on it. */
async function opened(key: string, overrides = {}): Promise<{ it: Harness; desk: Desk }> {
  const desk = new Desk(TITLES);
  const it = await openInbox(desk, overrides);
  await select(it, 'Dark theme again');
  await it.user.keyboard(key);
  return { it, desk };
}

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
