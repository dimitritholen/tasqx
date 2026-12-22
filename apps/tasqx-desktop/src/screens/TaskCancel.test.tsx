import { waitFor, within } from '@testing-library/react';

import { EDIT_CAPABILITIES, fails } from '../test/scripted';
import { button, changed, composer, daemon, DETAIL, EPOCH, held, open, pane } from '../test/pane';
import type { Harness } from '../test/harness';

async function askToCancel(it: Harness): Promise<HTMLElement> {
  await it.user.click(button('More actions for #2'));
  await it.user.click(within(pane()).getByRole('menuitem', { name: 'Cancel task…' }));
  return within(pane()).getByRole('group', { name: 'Cancel #2' });
}

describe('cancelling from the task pane (#109)', () => {
  it('says what it does to this task, then cancels against the copy that was read', async () => {
    const { script, server } = daemon({
      'task.cancel': () => {
        server.task = { ...DETAIL, status: 'cancelled', _rev: 8 };
        return { short_id: 2, status: 'cancelled', unblocked: [9, 11] };
      },
    });
    server.task = { ...DETAIL, status: 'active', active_since: EPOCH, blocks: [9, 11, 12, 13], recurrence: 'every 3 days' };
    const it = await open(script);
    const ask = await askToCancel(it);
    expect(ask).toHaveTextContent('Cancel #2?');
    expect(ask).toHaveTextContent('the clock stops and its time is kept');
    expect(ask).toHaveTextContent('It stops blocking #9, #11, #12 and 1 more.');
    expect(ask).toHaveTextContent('no next one is made');

    await it.user.click(button('Cancel task'));
    expect(await within(pane()).findByText('Cancelled #2. No longer blocked: #9 and #11.')).toBeInTheDocument();
    expect(it.transport.calls.find((call) => call.method === 'task.cancel')?.params).toEqual({ ref: 'uuid-2', expected_rev: 7 });
    await waitFor(() => expect(button('Reopen')).toHaveFocus());
    expect(within(pane()).getByText('cancelled')).toHaveClass('chip');
    await it.user.click(button('More actions for #2'));
    expect(within(pane()).queryByRole('menuitem', { name: 'Cancel task…' })).toBeNull();
  });

  it('takes the yes away when the task changed under the question, until it is read again', async () => {
    const { script, server } = daemon({ 'task.cancel': { short_id: 2, unblocked: [] } });
    const it = await open(script);
    const ask = await askToCancel(it);
    server.task = { ...DETAIL, title: 'Ship the pricing page and the API', _rev: 8 };
    changed(it);
    expect(await within(ask).findByRole('alert')).toHaveTextContent('It changed while you were reading.');
    expect(ask).toHaveTextContent('Ship the pricing page and the API');
    expect(within(ask).queryByRole('button', { name: 'Cancel task' })).toBeNull();
    await it.user.click(within(ask).getByRole('button', { name: 'I have read it' }));
    expect(within(ask).getByRole('button', { name: 'Keep it open' })).toHaveFocus();
    await it.user.click(within(ask).getByRole('button', { name: 'Cancel task' }));
    await waitFor(() => expect(it.transport.calls.find((call) => call.method === 'task.cancel')?.params).toEqual({ ref: 'uuid-2', expected_rev: 8 }));
  });

  it('shows a lost race and a held claim in the daemon’s words, and cancels nothing', async () => {
    const { script } = daemon({ 'task.cancel': fails('conflict', 'task #2 is claimed by builder-2') });
    const it = await open(script);
    const ask = await askToCancel(it);
    await it.user.click(within(ask).getByRole('button', { name: 'Cancel task' }));
    expect(await within(ask).findByRole('alert')).toHaveTextContent('conflict task #2 is claimed by builder-2');
    expect(button('Done')).toBeInTheDocument();
  });

  it('a task completed elsewhere meanwhile is not cancelled, and says so', async () => {
    const { script, server } = daemon();
    const it = await open(script);
    await askToCancel(it);
    server.task = { ...DETAIL, status: 'done', _rev: 8 };
    changed(it, 'done');
    expect(await within(pane()).findByText('#2 is done already; it was not cancelled from here.')).toBeInTheDocument();
    expect(within(pane()).queryByRole('group', { name: 'Cancel #2' })).toBeNull();
  });
});

describe('a question that changes while the reader is somewhere else', () => {
  const scrolled = vi.fn();
  beforeEach(() => {
    Element.prototype.scrollIntoView = scrolled;
  });
  afterEach(() => {
    delete (Element.prototype as Partial<Element>).scrollIntoView;
  });

  /** The question asked, the focus put where `go` puts it, and then the task changed by somebody else. */
  async function changedAfter(go: (it: Harness) => Promise<void>): Promise<void> {
    const { script, server } = daemon();
    const it = await open(script);
    const ask = await askToCancel(it);
    await go(it);
    scrolled.mockClear();
    server.task = { ...DETAIL, title: 'Ship the pricing page and the API', _rev: 8 };
    changed(it);
    expect(await within(ask).findByRole('alert')).toHaveTextContent('It changed while you were reading.');
  }

  it('moves neither the focus nor the scroll', async () => {
    await changedAfter((it) => it.user.type(composer(), 'half a'));
    expect(composer()).toHaveFocus();
    expect(scrolled).not.toHaveBeenCalled();
  });

  it('gives the harmless answer the focus where the reader was in the question', async () => {
    await changedAfter(async () => button('Cancel task').focus());
    expect(button('Keep it open')).toHaveFocus();
    expect(scrolled).toHaveBeenCalled();
  });
});

describe('a yes that was taken back before it was sent', () => {
  it('cancels nothing on a daemon where the task is read again first', async () => {
    const { script } = daemon({ 'task.cancel': { short_id: 2, unblocked: [] } });
    const known = script['core.capabilities'] as typeof EDIT_CAPABILITIES;
    script['core.capabilities'] = { ...known, params: { ...known.params, 'task.cancel': ['ref'] } };
    const it = await open(script);
    await askToCancel(it);
    const wire = held();
    it.transport.script['task.get'] = wire.answer;
    await it.user.click(button('Cancel task'));
    await it.user.click(button('Keep it open'));
    await wire.release(DETAIL);
    expect(it.transport.calls.filter((call) => call.method === 'task.cancel')).toEqual([]);
  });

  it('is not sent again after a refusal', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.cancel': wire.answer });
    const it = await open(script);
    await askToCancel(it);
    await it.user.click(button('Cancel task'));
    await it.user.click(button('Keep it open'));
    server.task = { ...DETAIL, tags: ['new'], _rev: 8 };
    await wire.release(fails('conflict', 'expected_rev 7 but task is at rev 8'));
    await waitFor(() => expect(it.store.getState().paneWrites).toEqual({}));
    expect(it.transport.calls.filter((call) => call.method === 'task.cancel')).toHaveLength(1);
  });
});
