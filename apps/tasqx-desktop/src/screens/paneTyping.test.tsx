import { waitFor, within } from '@testing-library/react';

import type { Harness } from '../test/harness';
import { button, calls, changed, check, composer, daemon, DETAIL, held, note, open, pane } from '../test/pane';
import { fails } from '../test/scripted';

/** Typing on while a save is out: it is the next edit, whatever it says and whatever the answer is (D329). */

const inPane = () => within(pane());

/** The task form with `First title` on its way. */
async function saving(it: Harness): Promise<HTMLElement> {
  await it.user.click(button('Edit'));
  const field = inPane().getByLabelText('Title');
  await it.user.clear(field);
  await it.user.type(field, 'First title');
  await it.user.click(button('Save'));
  return field;
}

async function retype(it: Harness, field: HTMLElement, text: string): Promise<void> {
  await it.user.clear(field);
  await it.user.type(field, text);
}

describe('typing on while Save is out', () => {
  it('keeps what was typed, on top of what was saved', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    const field = await saving(it);
    await it.user.clear(field);
    await it.user.type(field, 'Second title');
    server.task = { ...DETAIL, title: 'First title', _rev: 8 };
    await wire.release({ short_id: 2, _rev: 8, set: { title: 'First title' } });
    expect(inPane().getByLabelText('Title')).toHaveValue('Second title');
    expect(inPane().queryByRole('alert')).toBeNull();

    await it.user.click(button('Save'));
    expect(calls(it, 'task.modify').at(-1)).toEqual({ ref: 'uuid-2', set: { title: 'Second title' }, expected_rev: 8 });
    await wire.release({ short_id: 2, _rev: 9, set: { title: 'Second title' } });
    await waitFor(() => expect(inPane().queryByLabelText('Title')).toBeNull());
  });

  it('shows what somebody else changed right after it, instead of writing over it', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await it.user.type(await saving(it), ' v2');
    server.task = { ...DETAIL, title: 'Theirs', _rev: 9 };
    await wire.release({ short_id: 2, _rev: 8, set: { title: 'First title' } });
    expect(inPane().getByRole('alert')).toHaveTextContent('Changed elsewhere since you started editing (rev 8 → 9)');
    expect(inPane().getByLabelText('Title')).toHaveValue('First title v2');
  });
});

describe('what is typed while the write before it is out', () => {
  it('is an edit of the annotation, also when it is the text it started with', async () => {
    const wire = held();
    const { script, server } = daemon({ 'annotation.update': wire.answer });
    server.task = { ...DETAIL, annotations: [note('n1', 'Original')], annotations_total: 1 };
    const it = await open(script);
    await it.user.click(button('Edit annotation: Original'));
    const field = inPane().getByRole('textbox', { name: 'Annotation' });
    await retype(it, field, 'Sent');
    await it.user.click(button('Save'));
    await retype(it, field, 'Original');
    await it.user.click(button('Save'));
    server.task = { ...server.task, annotations: [note('n1', 'Sent')], _rev: 8 };
    await wire.release({ short_id: 2 });
    expect(inPane().getByRole('textbox', { name: 'Annotation' })).toHaveValue('Original');
    expect(inPane().queryByRole('alert')).toBeNull();

    await it.user.click(button('Save'));
    expect(calls(it, 'annotation.update').at(-1)).toEqual({ ref: 'uuid-2', annotation_id: 'n1', body: 'Original', expected_rev: 8 });
    server.task = { ...server.task, annotations: [note('n1', 'Original')], _rev: 9 };
    await wire.release({ short_id: 2 });
    await waitFor(() => expect(inPane().queryByRole('textbox', { name: 'Annotation' })).toBeNull());
  });

  it.each([true, false])('is the next link, also with the same text under another relation (typed again: %s)', async (again) => {
    const wire = held();
    const { script } = daemon({ 'dependency.add': wire.answer, 'link.add': { id: 'l1', created: true } });
    const it = await open(script);
    await it.user.click(button('Add a blocker or link'));
    await it.user.keyboard('#3');
    await inPane().findByRole('button', { name: '#3 Task 3' });
    await it.user.keyboard('{Enter}');
    await waitFor(() => expect(wire.waiting()).toBe(1));
    await it.user.selectOptions(inPane().getByRole('combobox'), 'references');
    const field = inPane().getByRole('textbox', { name: 'Task, document or project' });
    if (again) await retype(it, field, '#3');
    await wire.release({ short_id: 2 });
    expect(field).toHaveValue('#3');
    expect(calls(it, 'link.add')).toEqual([]);
  });

  it('is the next annotation, also when it is the same one', async () => {
    const wire = held();
    const { script } = daemon({ 'annotation.add': wire.answer });
    const it = await open(script);
    const field = composer();
    await it.user.type(field, 'same{Enter}');
    await retype(it, field, 'same');
    await wire.release({ short_id: 2 });
    expect(field).toHaveValue('same');
  });

  it('is the next evidence, and its form stays', async () => {
    const wire = held();
    const { script, server } = daemon({ 'check.set': wire.answer });
    server.task = { ...DETAIL, checks: [check('c1', 'it loads')] };
    const it = await open(script);
    await it.user.click(button('Mark with evidence: it loads'));
    const field = inPane().getByRole('textbox', { name: 'Evidence' });
    await it.user.type(field, 'same');
    await it.user.click(button('Passed'));
    await retype(it, field, 'same');
    await wire.release({ short_id: 2 });
    expect(inPane().getByRole('textbox', { name: 'Evidence' })).toHaveValue('same');
  });

  it('is an edit of the task’s field, also when it is what was sent', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await it.user.click(button('Edit'));
    const field = inPane().getByLabelText(/^Estimate/);
    await it.user.type(field, '120m');
    await it.user.click(button('Save'));
    await retype(it, field, '120m');
    server.task = { ...DETAIL, estimate: '2h', _rev: 8 };
    await wire.release({ short_id: 2, _rev: 8, set: { estimate: '2h' } });
    expect(inPane().getByLabelText(/^Estimate/)).toHaveValue('120m');
  });
});

describe('what is typed while its save is out and somebody else writes', () => {
  /** The annotation `Original` open for editing, with `Sent` on its way; what it says now is the server's. */
  async function sending() {
    const wire = held();
    const { script, server } = daemon({ 'annotation.update': wire.answer });
    const says = (body: string, _rev: number) => (server.task = { ...DETAIL, annotations: [note('n1', body)], annotations_total: 1, _rev });
    says('Original', 7);
    const it = await open(script);
    await it.user.click(button('Edit annotation: Original'));
    const field = inPane().getByRole('textbox', { name: 'Annotation' });
    await retype(it, field, 'Sent');
    await it.user.click(button('Save'));
    return { it, wire, field, says };
  }

  it.each([
    ['saved', 'Sent', { short_id: 2, _rev: 8 }],
    ['refused', 'Original', fails('conflict', 'it moved on')],
  ])('stays beside theirs when the save was %s, whatever it says', async (_how, text, answer) => {
    const { it, wire, field, says } = await sending();
    await retype(it, field, text);
    says('Theirs', 9);
    changed(it);
    await waitFor(() => expect(it.store.getState().selected.data?._rev).toBe(9));
    await wire.release(answer);
    expect(inPane().getByRole('textbox', { name: 'Annotation' })).toHaveValue(text);
    expect(inPane().getByRole('alert')).toHaveTextContent('Theirs');
  });

  it('stays in the form beside theirs, also when it is the title that was sent', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await retype(it, await saving(it), 'First title');
    server.task = { ...DETAIL, title: 'Theirs', _rev: 9 };
    changed(it);
    await waitFor(() => expect(it.store.getState().selected.data?._rev).toBe(9));
    await wire.release({ short_id: 2, _rev: 8, set: { title: 'First title' } });
    expect(inPane().getByLabelText('Title')).toHaveValue('First title');
    expect(within(inPane().getByRole('table', { name: 'Compare' })).getByRole('row', { name: 'Title First title Theirs' })).toBeInTheDocument();
  });

  it('waits its turn after Discard and reopening, and the first answer is no conflict', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await saving(it);
    await it.user.click(button('Discard'));
    await it.user.click(button('Edit'));
    await retype(it, inPane().getByLabelText('Title'), 'Second title');
    await it.user.click(button('Save'));
    expect(calls(it, 'task.modify')).toHaveLength(1);

    server.task = { ...DETAIL, title: 'First title', _rev: 8 };
    await wire.release({ short_id: 2, _rev: 8, set: { title: 'First title' } });
    expect(inPane().getByLabelText('Title')).toHaveValue('Second title');
    expect(inPane().queryByRole('alert')).toBeNull();
    await it.user.click(button('Save'));
    expect(calls(it, 'task.modify').at(-1)).toEqual({ ref: 'uuid-2', set: { title: 'Second title' }, expected_rev: 8 });
  });
});

describe('a save that got no answer', () => {
  const LOST = fails('transport_unavailable', 'socket closed');
  const OPEN = 'it may already be saved. Check before you try again.';

  it('is said in the form opened after Discard, and the comparison does not call it unsaved', async () => {
    const wire = held();
    const { script, server } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await saving(it);
    await it.user.click(button('Discard'));
    await it.user.click(button('Edit'));
    await retype(it, inPane().getByLabelText('Title'), 'Later title');
    await wire.release(LOST);
    expect(inPane().getByRole('alert')).toHaveTextContent(OPEN);

    server.task = { ...DETAIL, title: 'First title', _rev: 8 };
    changed(it);
    expect(await inPane().findByRole('table', { name: 'Compare' })).toBeInTheDocument();
    expect(inPane().getByRole('alert')).toHaveTextContent(`(rev 7 → 8). A change you made got no answer, so ${OPEN}`);
    expect(inPane().queryByText(/not saved/)).toBeNull();
    expect(inPane().getByLabelText('Title')).toHaveValue('Later title');
  });

  it('is said of the task once its form is gone, until the reader has checked', async () => {
    const wire = held();
    const { script } = daemon({ 'task.modify': wire.answer });
    const it = await open(script);
    await saving(it);
    await wire.release(LOST);
    await it.user.click(button('Discard'));
    expect(inPane().getByRole('alert')).toHaveTextContent(OPEN);
    await it.user.click(button('I have checked'));
    expect(inPane().queryByRole('alert')).toBeNull();
  });
});
