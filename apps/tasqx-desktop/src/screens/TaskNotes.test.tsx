import { act, waitFor, within } from '@testing-library/react';

import { button, changed, daemon, DETAIL, goOffline, note, open, pane } from '../test/pane';
import { fails } from '../test/scripted';

const NOTES = [note('n1', 'first finding'), note('n2', 'second finding')];
const noted = (annotations = NOTES, extra: object = {}) => ({
  ...DETAIL,
  annotations,
  annotations_total: annotations.length,
  ...extra,
});
const field = () => within(pane()).getByRole('textbox', { name: 'Annotation' });

describe('annotations in the task pane (#112)', () => {
  it('edits one in place, against the revision that was read', async () => {
    const { script, server } = daemon({
      'annotation.update': (params: Record<string, unknown>) => {
        server.task = noted([note('n1', String(params['body'])), NOTES[1]!], { _rev: 8 });
        return { short_id: 2 };
      },
    });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    expect(field()).toHaveFocus();
    await it.user.keyboard(' and more{Control>}{Enter}{/Control}');
    expect(await within(pane()).findByText('first finding and more')).toHaveClass('note-body');
    expect(it.transport.calls.find((call) => call.method === 'annotation.update')?.params).toEqual({
      ref: 'uuid-2',
      annotation_id: 'n1',
      body: 'first finding and more',
      expected_rev: 7,
    });
    await waitFor(() => expect(button('Edit annotation: first finding and more')).toHaveFocus());
  });

  it('Esc closes an edit nothing was typed in; one with text is left, not lost', async () => {
    const { script, server } = daemon();
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    await it.user.keyboard('{Escape}');
    expect(within(pane()).queryByRole('textbox', { name: 'Annotation' })).toBeNull();
    await waitFor(() => expect(button('Edit annotation: first finding')).toHaveFocus());
    await it.user.keyboard('{Enter}!{Escape}');
    expect(within(pane()).queryByRole('textbox', { name: 'Annotation' })).toBeNull();
    expect(pane()).toBeInTheDocument();
    expect(within(pane()).getByText(/Your unsaved edit of this is kept/)).toBeInTheDocument();
    await waitFor(() => expect(button('Edit annotation: first finding')).toHaveFocus());
    await it.user.keyboard('{Enter}');
    expect(field()).toHaveValue('first finding!');
    await act(() => it.store.selectTask(1));
    await act(() => it.store.selectTask(2));
    expect(field()).toHaveValue('first finding!');
  });

  it('a revision that moved for another reason is not a conflict', async () => {
    const { script, server } = daemon({
      'annotation.update': (params: Record<string, unknown>) => {
        if (params['expected_rev'] === 7) {
          server.task = noted(NOTES, { _rev: 8, tags: ['late'] });
          return fails('conflict', 'expected_rev 7 but task is at rev 8');
        }
        server.task = noted([note('n1', String(params['body'])), NOTES[1]!], { _rev: 9 });
        return { short_id: 2 };
      },
    });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    await it.user.keyboard('!');
    await it.user.click(button('Save'));
    expect(await within(pane()).findByText('first finding!')).toHaveClass('note-body');
    const revs = it.transport.calls.filter((call) => call.method === 'annotation.update').map((call) => call.params?.['expected_rev']);
    expect(revs).toEqual([7, 8]);
  });

  it('one changed elsewhere is shown beside what was typed, and written over only when asked', async () => {
    const { script, server } = daemon({
      'annotation.update': () => {
        server.task = noted([note('n1', 'theirs'), NOTES[1]!], { _rev: 8 });
        return fails('conflict', 'expected_rev 7 but task is at rev 8');
      },
    });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    await it.user.keyboard(' mine');
    await it.user.click(button('Save'));
    expect(await within(pane()).findByText('theirs')).toBeInTheDocument();
    expect(within(pane()).getByText(/What is stored now differs from what is in this form/)).toBeInTheDocument();
    expect(field()).toHaveValue('first finding mine');
    expect(within(pane()).queryByRole('button', { name: 'Save' })).toBeNull();
    expect(it.transport.countOf('annotation.update')).toBe(1);

    await it.user.click(button('Use theirs'));
    expect(within(pane()).getByText('theirs')).toHaveClass('note-body');
    expect(it.transport.countOf('annotation.update')).toBe(1);
  });

  it('an edit nothing was typed in follows the note instead of asking', async () => {
    const { script, server } = daemon();
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    server.task = noted([note('n1', 'theirs'), NOTES[1]!], { _rev: 8 });
    changed(it, 'annotation.update');
    await waitFor(() => expect(field()).toHaveValue('theirs'));
    expect(within(pane()).queryByRole('alert')).toBeNull();
  });

  it('keeps what was typed when the note itself is removed elsewhere', async () => {
    const { script, server } = daemon({ 'annotation.add': { short_id: 2 } });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    await it.user.keyboard(' mine');
    server.task = noted([NOTES[1]!], { _rev: 8, annotations_removed: [{ id: 'n1', removed: DETAIL.created }] });
    changed(it, 'annotation.remove');
    const orphan = await within(pane()).findByRole('group', { name: /^Unsent text/ });
    expect(orphan).toHaveTextContent('was removed elsewhere');
    expect(orphan).toHaveTextContent('first finding mine');
    await it.user.click(within(orphan).getByRole('button', { name: /^Add as a new annotation/ }));
    await waitFor(() => expect(within(pane()).queryByRole('group', { name: /^Unsent text/ })).toBeNull());
    expect(it.transport.calls.find((call) => call.method === 'annotation.add')?.params).toEqual({ ref: 'uuid-2', body: 'first finding mine' });
  });

  it('moves the last one to another task and says which', async () => {
    const { script, server } = daemon({
      'annotation.move': () => {
        server.task = noted([], { _rev: 8 });
        return { short_id: 2, to: { short_id: 12, title: 'The API' } };
      },
    });
    server.task = noted([NOTES[0]!]);
    const it = await open(script);
    await it.user.click(button('Move annotation: first finding'));
    await it.user.keyboard('{Escape}');
    expect(button('Move annotation: first finding')).toHaveFocus();
    await it.user.keyboard('{Enter}#12');
    expect(await within(pane()).findByRole('button', { name: '#12 Task 12' })).toBeInTheDocument();
    await it.user.keyboard('{Enter}');
    expect(await within(pane()).findByText('Moved to #12 The API.')).toBeInTheDocument();
    expect(it.transport.calls.find((call) => call.method === 'annotation.move')?.params).toEqual({ ref: 'uuid-2', annotation_id: 'n1', to: 'uuid-12' });
    expect(within(pane()).queryByText('first finding')).toBeNull();
  });

  it('a move that is refused keeps the note and the target, in the daemon’s words', async () => {
    const { script, server } = daemon({ 'annotation.move': fails('bad_request', 'it was removed') });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Move annotation: first finding'));
    await it.user.keyboard('99');
    await it.user.click(await within(pane()).findByRole('button', { name: 'Move' }));
    expect(await within(pane()).findByText('it was removed')).toBeInTheDocument();
    expect(within(pane()).getByRole('textbox', { name: 'Move to task' })).toHaveValue('99');
    expect(within(pane()).getByText('first finding')).toBeInTheDocument();
  });

  it('quotes the one it is about to erase, and asks again if its text changes', async () => {
    const { script, server } = daemon({ 'annotation.remove': { short_id: 2 } });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Remove annotation: first finding'));
    const ask = within(pane()).getByRole('group', { name: /Remove annotation/ });
    expect(ask).toHaveTextContent('erased for good');
    expect(ask).toHaveTextContent('first finding');
    server.task = noted([note('n1', 'first finding, now important'), NOTES[1]!], { _rev: 8 });
    changed(it, 'annotation.update');
    expect(await within(pane()).findByRole('button', { name: 'I have read it' })).toBeInTheDocument();
    expect(it.transport.countOf('annotation.remove')).toBe(0);
    await it.user.click(button('I have read it'));
    await it.user.click(button('Remove annotation'));
    await waitFor(() =>
      expect(it.transport.calls.find((call) => call.method === 'annotation.remove')?.params).toEqual({ ref: 'uuid-2', annotation_id: 'n1', expected_rev: 8 }),
    );
  });

  it('a newer note arriving above does not move the question to it', async () => {
    const { script, server } = daemon({ 'annotation.remove': { short_id: 2 } });
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Remove annotation: second finding'));
    server.task = noted([...NOTES, note('n3', 'just in')], { _rev: 8 });
    changed(it, 'annotation.add');
    await within(pane()).findByText('just in');
    await it.user.click(button('Remove annotation'));
    await waitFor(() =>
      expect(it.transport.calls.find((call) => call.method === 'annotation.remove')?.params?.['annotation_id']).toBe('n2'),
    );
  });

  it('offline keeps an edit, takes no more of it, and saves nothing', async () => {
    const { script, server } = daemon();
    server.task = noted();
    const it = await open(script);
    await it.user.click(button('Edit annotation: first finding'));
    await it.user.keyboard('!');
    await goOffline(it);
    expect(field()).toHaveValue('first finding!');
    expect(field()).toHaveAttribute('readonly');
    expect(button('Save')).toBeDisabled();
    expect(button('Remove annotation: second finding')).toBeDisabled();
  });
});
