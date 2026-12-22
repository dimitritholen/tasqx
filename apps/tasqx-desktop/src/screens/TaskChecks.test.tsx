import { act, waitFor, within } from '@testing-library/react';

import type { Check, TaskDetail } from '../api/types';
import { button, changed, check, daemon, DETAIL, goOffline, open, pane } from '../test/pane';
import { fails } from '../test/scripted';

const checked = (checks: Check[], extra: Partial<TaskDetail> = {}): TaskDetail => ({ ...DETAIL, checks, ...extra });
const FAILED: Check = { ...check('c1', 'the grid renders', 'failed'), evidence: 'blank at 640px' };
const evidence = () => within(pane()).getByRole('textbox', { name: 'Evidence' });
const form = () => within(pane()).getByRole('group', { name: 'Mark check: the grid renders' });

/** A daemon that marks its one check as the engine does: no evidence sent keeps the old one. */
function marks(first: Check) {
  const it = daemon({
    'check.set': (params: Record<string, unknown>) => {
      const [was] = it.server.task.checks;
      const next = { ...was!, state: params['state'] as Check['state'], evidence: (params['evidence'] as string) ?? was!.evidence };
      it.server.task = checked([next], { _rev: it.server.task._rev + 1 });
      return { short_id: 2 };
    },
  });
  it.server.task = checked([first]);
  return it;
}

describe('checks in the task pane (#113)', () => {
  it('marks one failed with its evidence, against the revision that was read', async () => {
    const it = await open(marks(check('c1', 'the grid renders')).script);
    await it.user.click(button('Mark with evidence: the grid renders'));
    expect(evidence()).toHaveFocus();
    await it.user.keyboard('blank at 640px');
    await it.user.click(within(form()).getByRole('button', { name: 'Failed' }));
    expect(await within(pane()).findByText('failed')).toBeInTheDocument();
    expect(within(pane()).getByText('blank at 640px')).toHaveClass('pane-evidence');
    expect(it.transport.calls.find((call) => call.method === 'check.set')?.params).toEqual({
      ref: 'uuid-2',
      check_id: 'c1',
      state: 'failed',
      evidence: 'blank at 640px',
      expected_rev: 7,
    });
    expect(within(pane()).queryByRole('textbox', { name: 'Evidence' })).toBeNull();
    expect(button('Mark with evidence: the grid renders')).toHaveFocus();
  });

  it('a pass does not carry the evidence of a failure without saying so', async () => {
    const it = await open(marks(FAILED).script);
    await it.user.click(button('Mark passed…: the grid renders'));
    expect(it.transport.countOf('check.set')).toBe(0);
    expect(within(form()).getByText('The evidence above stays with it.')).toBeInTheDocument();
    await it.user.keyboard('snapshot 12');
    expect(within(form()).getByText('This replaces the evidence above.')).toBeInTheDocument();
    await it.user.click(within(form()).getByRole('button', { name: 'Passed' }));
    expect(await within(pane()).findByText('snapshot 12')).toHaveClass('pane-evidence');
    expect(within(pane()).queryByText('blank at 640px')).toBeNull();
    expect(button('Reopen check: the grid renders')).toBeInTheDocument();
  });

  it('new evidence can be given without changing the state', async () => {
    const it = await open(marks(FAILED).script);
    await it.user.click(button('Mark with evidence: the grid renders'));
    expect(within(form()).queryByRole('button', { name: 'Still failed' })).toBeNull();
    await it.user.keyboard('blank at 800px too');
    await it.user.click(within(form()).getByRole('button', { name: 'Still failed' }));
    expect(await within(pane()).findByText('blank at 800px too')).toHaveClass('pane-evidence');
    expect(it.transport.calls.find((call) => call.method === 'check.set')?.params).toMatchObject({ state: 'failed' });
  });

  it('a mark that loses the race says so and keeps the evidence typed', async () => {
    const { script, server } = daemon({
      'check.set': () => {
        server.task = checked([FAILED], { _rev: 8 });
        return fails('conflict', 'expected_rev 7 but task is at rev 8', { expected: 7, current: 8 });
      },
    });
    server.task = checked([check('c1', 'the grid renders')]);
    const it = await open(script);
    await it.user.click(button('Mark with evidence: the grid renders'));
    await it.user.keyboard('looked fine');
    await it.user.click(within(form()).getByRole('button', { name: 'Passed' }));
    expect(await within(form()).findByRole('alert')).toHaveTextContent('It changed since you saw it. This is how it is now.');
    expect(evidence()).toHaveValue('looked fine');
    expect(within(pane()).getByText('blank at 640px')).toBeInTheDocument();
    expect(it.transport.countOf('check.set')).toBe(1);
  });

  it('Esc closes the form, and what was typed is there when it opens again', async () => {
    const it = await open(marks(check('c1', 'the grid renders')).script);
    await it.user.click(button('Mark with evidence: the grid renders'));
    await it.user.keyboard('half a sen{Escape}');
    expect(within(pane()).queryByRole('textbox', { name: 'Evidence' })).toBeNull();
    expect(button('Mark with evidence: the grid renders')).toHaveFocus();
    await act(() => it.store.selectTask(1));
    await act(() => it.store.selectTask(2));
    expect(evidence()).toHaveValue('half a sen');
  });

  it('removing one names it and its evidence, and never takes the one that slides into its place', async () => {
    const { script, server } = daemon({ 'check.remove': { short_id: 2 } });
    server.task = checked([FAILED, check('c2', 'docs updated')]);
    const it = await open(script);
    await it.user.click(button('Remove check: the grid renders'));
    const ask = within(pane()).getByRole('group', { name: 'Remove check: the grid renders' });
    expect(ask).toHaveTextContent('Remove this failed check from #2, and its evidence? Undo does not bring it back.');
    expect(ask).toHaveTextContent('blank at 640px');

    server.task = checked([check('c2', 'docs updated')], { _rev: 8 });
    changed(it, 'check.remove');
    expect(await within(pane()).findByText('That check was already gone; nothing was removed.')).toBeInTheDocument();
    expect(within(pane()).queryByRole('button', { name: 'Remove check' })).toBeNull();
    expect(it.transport.countOf('check.remove')).toBe(0);

    await it.user.click(button('Remove check: docs updated'));
    await it.user.click(button('Remove check'));
    await waitFor(() => expect(it.transport.calls.find((call) => call.method === 'check.remove')?.params).toEqual({ ref: 'uuid-2', check_id: 'c2', expected_rev: 8 }));
  });

  it('offline keeps the form and its text and marks nothing', async () => {
    const it = await open(marks(check('c1', 'the grid renders')).script);
    await it.user.click(button('Mark with evidence: the grid renders'));
    await it.user.keyboard('seen');
    await goOffline(it);
    expect(evidence()).toHaveValue('seen');
    expect(evidence()).toHaveAttribute('readonly');
    for (const name of ['Passed', 'Failed']) expect(within(form()).getByRole('button', { name })).toBeDisabled();
    expect(button('Remove check: the grid renders')).toBeDisabled();
  });
});
