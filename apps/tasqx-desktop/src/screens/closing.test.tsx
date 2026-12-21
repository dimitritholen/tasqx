import { act, screen, within } from '@testing-library/react';

import { baselineScript } from '../test/harness';
import type { Harness } from '../test/harness';
import { nativeWindow, noNativeWindow, question } from '../test/closing';
import { button, check, composer, daemon, DETAIL, goOffline, held, note, open, pane } from '../test/pane';
import { fails, taskList, taskRow } from '../test/scripted';

/** Closing the window asks first when something would be lost, and says what (task 209). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

const FULL = { ...DETAIL, annotations: [note('n1', 'first finding')], annotations_total: 1, checks: [check('c1', 'docs updated')] };
const ON = '#2 “Ship the pricing page”';

async function opened(overrides = {}): Promise<Harness> {
  const { script, server } = daemon(overrides);
  server.task = FULL;
  return open(script);
}

const asked = () => within(question()!);
const listed = (name: string | RegExp) => within(asked().getByRole('list', { name })).getAllByRole('listitem').map((item) => item.textContent);

it('closes at once with nothing typed and nothing on its way', async () => {
  const it = await opened();
  await it.user.click(button('Edit'));
  expect(await native.close()).toBe(true);
  expect(question()).toBeNull();
  expect(native.heard()).toBe(0);
});

describe('asks and names what was typed', () => {
  const inPane = () => within(pane());
  it.each<[string, (it: Harness) => Promise<void>, string]>([
    ['the edit form', async ({ user }) => {
      await user.click(button('Edit'));
      await user.type(inPane().getByLabelText('Title'), ' now');
    }, `changes to ${ON}Title: Ship the pricing page now`],
    ['a new annotation', ({ user }) => user.type(composer(), 'my words'), `an annotation for ${ON}my words`],
    ['a tag', async ({ user }) => {
      await user.click(button('Add a tag'));
      await user.keyboard('web');
    }, `a tag for ${ON}web`],
    ['a check', async ({ user }) => {
      await user.click(button('Add a check'));
      await user.keyboard('it works');
    }, `a check for ${ON}it works`],
    ['a link', async ({ user }) => {
      await user.click(button('Add a blocker or link'));
      await user.type(inPane().getByRole('textbox', { name: 'Task' }), 'prices');
    }, `what to link it to for ${ON}prices`],
    ['evidence', async ({ user }) => {
      await user.click(button(/^Mark with evidence/));
      await user.type(inPane().getByLabelText('Evidence'), 'seen');
    }, `evidence for a check, “docs updated” for ${ON}seen`],
    ['an annotation being edited', async ({ user }) => {
      await user.click(button(/^Edit annotation/));
      await user.type(inPane().getByLabelText('Annotation'), '!');
    }, `an edit of an annotation, “first finding” for ${ON}first finding!`],
    ['a new task', async ({ user }) => {
      await user.click(screen.getByRole('button', { name: 'New task' }));
      const form = within(screen.getByRole('form', { name: 'New task' }));
      await user.type(form.getByLabelText('Title'), 'Call the bank');
      await user.type(form.getByLabelText('Due'), 'friday');
    }, 'a new taskTitle: Call the bank\nDue: friday'],
  ])('in %s', async (_, type, line) => {
    const it = await opened();
    await type(it);
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([line]);
    expect(native.heard()).toBe(1);
  });

  it('also for a task that is not in the pane any more', async () => {
    const it = await opened();
    await it.user.type(composer(), 'my words');
    await act(async () => void (window.location.hash = '#/tasks?sel=1'));
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`an annotation for ${ON}my words`]);
  });
});

it('asks for a note, a memory document and nothing that is only a filter', async () => {
  const script = baselineScript(taskList([taskRow({ short_id: 1 })]), {});
  const it = await open(script, '#/notes');
  await it.user.type(screen.getByRole('textbox', { name: /^Search/ }), 'bank');
  expect(await native.close()).toBe(true);
  await it.user.type(screen.getByPlaceholderText(/^An idea/), 'read this');
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual(['a noteread this']);
  await it.user.click(asked().getByRole('button', { name: 'Stay' }));

  await act(async () => void (window.location.hash = '#/memory'));
  await it.user.click(await screen.findByRole('button', { name: 'Add document' }));
  await it.user.type(screen.getByLabelText('Body'), 'a ruling');
  expect(await native.close()).toBe(false);
  // The note is still there, on a screen that is not.
  expect(listed('Not saved')).toEqual(['a noteread this', 'a memory documentBody: a ruling']);
});

describe('goes field by field', () => {
  const inPane = () => within(pane());
  const wire = held();

  it('and not by an edit that was typed and taken back', async () => {
    const it = await opened();
    await it.user.click(button(/^Edit annotation/));
    await it.user.type(inPane().getByLabelText('Annotation'), 'x{Backspace}');
    expect(await native.close()).toBe(true);
    await it.user.click(button('Edit'));
    await it.user.type(inPane().getByLabelText('Title'), 'x{Backspace}');
    expect(await native.close()).toBe(true);
  });

  it('and calls no field unsaved that is in the write on its way', async () => {
    const it = await opened({ 'task.modify': wire.answer });
    await it.user.click(button('Edit'));
    await it.user.type(inPane().getByLabelText('Title'), ' now');
    await it.user.click(button('Save'));
    await it.user.type(inPane().getByLabelText('Estimate'), '2h');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`changes to ${ON}Estimate: 2h`]);
    expect(listed(/^Still being sent/)).toEqual([`changes to ${ON}`]);
  });
});

describe('a write', () => {
  const wire = held();
  it('that is still on its way is named, and what was typed since beside it', async () => {
    const it = await opened({ 'annotation.add': wire.answer });
    await it.user.type(composer(), 'B{Enter}');
    expect(await native.close()).toBe(false);
    expect(listed('Still being sent, so it may or may not be saved')).toEqual([`an annotation for ${ON}`]);
    expect(asked().queryByRole('list', { name: 'Not saved' })).toBeNull();
    await it.user.keyboard('{Escape}');
    await it.user.type(composer(), 'C');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`an annotation for ${ON}BC`]);
    expect(listed(/^Still being sent/)).toHaveLength(1);
    await wire.release({});
    expect(asked().queryByRole('list', { name: /^Still being sent/ })).toBeNull();
  });

  it('of a button counts, and when it lands the question says that nothing is left', async () => {
    const it = await opened({ 'task.done': wire.answer });
    await it.user.click(button('Done'));
    expect(await native.close()).toBe(false);
    expect(listed(/^Still being sent/)).toEqual([`a change to ${ON}`]);
    await wire.release({});
    expect(asked().getByRole('status')).toHaveTextContent('Nothing is unsaved or on its way any more.');
    expect(asked().getByRole('button', { name: 'Stay' })).toHaveFocus();
  });

  it('that was acknowledged is saved, also while the read after it is out', async () => {
    const it = await opened({ 'annotation.add': wire.answer });
    await it.user.type(composer(), 'B{Enter}');
    it.transport.script['task.get'] = () => new Promise(() => undefined);
    expect(await native.close()).toBe(false);
    await wire.release({});
    expect(asked().getByRole('status')).toHaveTextContent('Nothing is unsaved');
    await it.user.keyboard('{Escape}');
    expect(await native.close()).toBe(true);
    await it.user.type(composer(), 'C');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`an annotation for ${ON}BC`]);
    expect(asked().queryByRole('list', { name: /^Still being sent/ })).toBeNull();
  });

  it('made outside the pane counts too', async () => {
    const it = await opened();
    it.transport.script['tag.add'] = wire.answer;
    act(() => void it.controller.client.request('tag.add', { ref: 'x', tags: ['y'] }).catch(() => undefined));
    expect(await native.close()).toBe(false);
    expect(listed(/^Still being sent/)).toEqual(['a change']);
    await wire.release({});
    expect(asked().getByRole('status')).toHaveTextContent('Nothing is unsaved');
  });

  it('that only reads does not hold the window', async () => {
    const it = await opened();
    it.transport.script['task.list'] = wire.answer;
    act(() => void it.controller.client.request('task.list', {}).catch(() => undefined));
    expect(await native.close()).toBe(true);
  });

  it('that got no answer is one too, and is not said to be lost', async () => {
    const it = await opened({ 'task.done': fails('transport_unavailable', 'socket closed') });
    await it.user.click(button('Done'));
    expect(await native.close()).toBe(false);
    expect(listed('Got no answer, so it may already be saved')).toEqual([`a change to ${ON}`]);
    await it.user.click(asked().getByRole('button', { name: 'Stay' }));
    await it.user.click(button('I have checked what was sent to /tmp/scripted/tasks.db'));
    expect(await native.close()).toBe(true);
  });
});

describe('the question', () => {
  async function typing(): Promise<{ it: Harness; field: HTMLTextAreaElement }> {
    const it = await opened();
    const field = composer() as HTMLTextAreaElement;
    await it.user.type(field, 'my words');
    field.setSelectionRange(3, 5, 'backward');
    return { it, field };
  }

  it.each([['Enter', '{Enter}'], ['Escape', '{Escape}']])('stays by %s, with the text, the caret and the focus as they were', async (_, key) => {
    const { it, field } = await typing();
    await native.close();
    expect(asked().getByRole('button', { name: 'Stay' })).toHaveFocus();
    await it.user.keyboard(key);
    expect(question()).toBeNull();
    expect(field).toHaveFocus();
    expect([field.value, field.selectionStart, field.selectionEnd, field.selectionDirection]).toEqual(['my words', 3, 5, 'backward']);
    expect(native.destroy).not.toHaveBeenCalled();
    expect(await native.close()).toBe(false);
  });

  it('closes the window when told to', async () => {
    const { it } = await typing();
    await native.close();
    await it.user.tab();
    expect(asked().getByRole('button', { name: 'Close anyway' })).toHaveFocus();
    await it.user.keyboard('{Enter}');
    expect(native.destroy).toHaveBeenCalledTimes(1);
  });

  it('says that the window could not be closed, and goes on guarding it', async () => {
    const { it, field } = await typing();
    native.destroy.mockRejectedValueOnce(new Error('denied'));
    await native.close();
    await it.user.click(asked().getByRole('button', { name: 'Close anyway' }));
    expect(asked().getByRole('alert')).toHaveTextContent('The window could not be closed.');
    await it.user.click(asked().getByRole('button', { name: 'Stay' }));
    expect(field).toHaveFocus();
    expect(await native.close()).toBe(false);
    expect(asked().queryByRole('alert')).toBeNull();
    expect(native.unlisten).not.toHaveBeenCalled();
  });

  it('stays by a press beside it, and not by one on it', async () => {
    const { it, field } = await typing();
    await native.close();
    await it.user.click(asked().getByRole('heading'));
    expect(question()).not.toBeNull();
    await it.user.click(question()!.parentElement!);
    expect(question()).toBeNull();
    expect(field).toHaveFocus();
  });

  it('keeps Tab between its answers, both ways', async () => {
    const { it } = await typing();
    await native.close();
    const [stay, close] = ['Stay', 'Close anyway'].map((name) => asked().getByRole('button', { name }));
    await it.user.tab();
    expect(close).toHaveFocus();
    await it.user.tab();
    expect(stay).toHaveFocus();
    await it.user.tab({ shift: true });
    expect(close).toHaveFocus();
  });

  it('is one question however often the window is asked to close', async () => {
    const { it, field } = await typing();
    await native.close();
    await it.user.tab();
    expect(await native.close()).toBe(false);
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1);
    expect(asked().getByRole('button', { name: 'Stay' })).toHaveFocus();
    expect(native.heard()).toBe(2);
    await it.user.keyboard('{Escape}');
    expect(field).toHaveFocus();
  });

  it('keeps its keys to itself, and works while the daemon is away', async () => {
    const { it } = await typing();
    await goOffline(it);
    expect(await native.close()).toBe(false);
    await it.user.keyboard('n?');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(listed('Not saved')).toHaveLength(1);
  });

  it('that cannot be made does not hold the window', async () => {
    const { it } = await typing();
    vi.spyOn(it.store, 'getState').mockImplementationOnce(() => {
      throw new Error('broken');
    });
    expect(await native.close()).toBe(true);
  });
});
