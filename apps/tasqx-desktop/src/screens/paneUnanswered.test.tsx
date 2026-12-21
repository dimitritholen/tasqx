import { act, waitFor, within } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { button, calls, changed, check, daemon, DETAIL, held, note, open, pane } from '../test/pane';
import { fails, graphEdge, graphNode, graphResult, taskDetail } from '../test/scripted';

/** A write that got no answer is one fact of its task: whatever it was made in, and whatever is open now (D329). */

const LOST = fails('transport_unavailable', 'socket closed');
const OPEN = 'A change you made got no answer, so it may already be saved. Check before you try again.';

const inPane = () => within(pane());
const alerts = () => inPane().queryAllByRole('alert').map((alert) => alert.textContent);

const ROOT = 'task:uuid-2';
const LINK = graphEdge(ROOT, 'memory:d1', { id: 'link:l1', relation: 'references', source: 'links' });
const FULL = {
  ...DETAIL,
  tags: ['web'],
  annotations: [note('n1', 'first finding')],
  annotations_total: 1,
  checks: [check('c1', 'docs updated')],
  depends_on: [5],
  unmet_blockers: [{ short_id: 5, title: 'Set the prices' }],
} as typeof DETAIL;

/** #2 with one of everything on it, on a daemon that takes its time over `method`. */
async function having(method: string) {
  const wire = held();
  const nodes = [
    graphNode(ROOT, { short_id: 2 }),
    graphNode('task:uuid-5', { short_id: 5, label: 'Set the prices' }),
    graphNode('memory:d1', { label: 'The decision' }),
  ];
  const { script, server } = daemon({ [method]: wire.answer, 'graph.query': graphResult(ROOT, nodes, [LINK]) });
  server.task = FULL;
  const read = script['task.get'] as (params: Record<string, unknown>) => unknown;
  script['task.get'] = (params: Record<string, unknown>) =>
    params['ref'] === 'uuid-5' ? taskDetail({ short_id: 5, title: 'Set the prices' }) : read(params);
  const it = await open(script);
  return { it, wire, server };
}

async function retype(it: Harness, field: HTMLElement, text: string): Promise<void> {
  await it.user.clear(field);
  await it.user.type(field, text);
}

/** The form with `First title` sent and, over it, `Later title` typed. */
async function typedOver(it: Harness): Promise<void> {
  await it.user.click(button('Edit'));
  await retype(it, inPane().getByLabelText('Title'), 'First title');
  await it.user.click(button('Save'));
  await retype(it, inPane().getByLabelText('Title'), 'Later title');
}

async function haveChecked(it: Harness): Promise<void> {
  await it.user.click(button('I have checked'));
  expect(inPane().queryByText(OPEN)).toBeNull();
}

describe('a question answered yes and closed before the daemon answers', () => {
  it.each([
    ['annotation.remove', /^Remove annotation: /, 'Remove annotation', 'Keep'],
    ['check.remove', /^Remove check: /, 'Remove check', 'Keep'],
    ['dependency.remove', /^Remove dependency/, 'Remove dependency', 'Keep'],
    ['link.remove', /^Remove link/, 'Remove link', 'Keep'],
    ['tag.remove', /^Remove tag /, 'Remove tag', 'Keep'],
    ['task.cancel', 'Cancel task…', 'Cancel task', 'Keep it open'],
  ])('%s without an answer is said, until the reader has checked', async (method, opener, yes, keep) => {
    const { it, wire } = await having(method);
    if (method === 'task.cancel') {
      await it.user.click(button(/^More/));
      await it.user.click(inPane().getByRole('menuitem', { name: opener }));
    } else {
      await it.user.click(await inPane().findByRole('button', { name: opener }));
    }
    await it.user.click(button(yes));
    await waitFor(() => expect(wire.waiting()).toBe(1));
    await it.user.click(button(keep));
    expect(inPane().queryByRole('button', { name: yes })).toBeNull();
    expect(alerts()).toEqual([]);
    await wire.release(LOST);
    expect(alerts()).toEqual([expect.stringContaining(OPEN)]);
    await haveChecked(it);
    expect(alerts()).toEqual([]);
  });

  it('does not call it untouched when the item is gone after all', async () => {
    const { it, wire, server } = await having('annotation.remove');
    await it.user.click(button(/^Remove annotation: /));
    await it.user.click(button('Remove annotation'));
    await wire.release(LOST);
    server.task = { ...FULL, annotations: [], annotations_total: 0, _rev: 8 };
    changed(it);
    expect(await inPane().findByText('That annotation is gone.')).toBeInTheDocument();
    expect(alerts()).toEqual([expect.stringContaining(OPEN)]);
  });
});

describe('a form', () => {
  it('sent without an answer says it once, also when another form is open', async () => {
    const { it, wire } = await having('tag.add');
    await it.user.click(button('Add a tag'));
    await it.user.keyboard('blue{Enter}');
    await waitFor(() => expect(wire.waiting()).toBe(1));
    await it.user.keyboard('{Escape}');
    await it.user.click(button('Edit'));
    await wire.release(LOST);
    expect(alerts()).toEqual([expect.stringContaining(OPEN)]);
    await haveChecked(it);
  });

  it('keeps what was typed when the reader has checked, in the comparison too', async () => {
    const { it, wire, server } = await having('task.modify');
    await typedOver(it);
    await wire.release(LOST);
    server.task = { ...FULL, title: 'First title', _rev: 8 };
    changed(it);
    expect(await inPane().findByRole('table', { name: 'Compare' })).toBeInTheDocument();
    expect(inPane().getByText(OPEN)).toBeInTheDocument();
    expect(inPane().getByText(/rev 7 → 8/)).toHaveTextContent('That may be your own change.');
    expect(inPane().queryByText(/not saved/)).toBeNull();

    await haveChecked(it);
    expect(inPane().getByRole('table', { name: 'Compare' })).toBeInTheDocument();
    expect(inPane().getByLabelText('Title')).toHaveValue('Later title');
    await it.user.click(button('Retry'));
    expect(calls(it, 'task.modify').at(-1)).toEqual({ ref: 'uuid-2', set: { title: 'Later title' }, expected_rev: 8 });
  });

  it('opened after Discard says it, and so does the task once that is closed', async () => {
    const { it, wire } = await having('task.modify');
    await typedOver(it);
    await it.user.click(button('Discard'));
    await it.user.click(button('Edit'));
    await wire.release(LOST);
    expect(inPane().getByText(OPEN)).toBeInTheDocument();
    await it.user.click(button('Discard'));
    expect(inPane().getByText(OPEN)).toBeInTheDocument();
    await haveChecked(it);
  });
});

it('is a fact of its own task, still there when the reader comes back to it', async () => {
  const { it, wire } = await having('annotation.remove');
  await it.user.click(button(/^Remove annotation: /));
  await it.user.click(button('Remove annotation'));
  await act(() => it.store.selectTask(1));
  await wire.release(LOST);
  expect(alerts()).toEqual([]);
  await act(() => it.store.selectTask(2));
  expect(alerts()).toEqual([expect.stringContaining(OPEN)]);
});
