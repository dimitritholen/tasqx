import { act, screen, waitFor, within } from '@testing-library/react';

import { fails, MEMORY_CAPABILITIES } from '../test/scripted';
import { changeElsewhere, FROM_FILE, memoryDaemon, openDoc, pane, RUNBOOK, sentTo } from '../test/memory';

const save = () => pane().getByRole('button', { name: 'Save' });
const READ = 'I have read it';
const storedNow = () => pane().getByRole('region', { name: 'Stored now' });

async function edit(doc = RUNBOOK, overrides = {}) {
  const { script, server } = memoryDaemon(doc, overrides);
  const it = await openDoc(script);
  await it.user.click(pane().getByRole('button', { name: 'Edit' }));
  return { it, server };
}

describe('editing a memory doc', () => {
  it('sends the fields that were changed and no other, for the revision that was read', async () => {
    const { it } = await edit();
    expect(save()).toBeDisabled();
    await it.user.type(pane().getByLabelText('Title'), ' for deploys');
    await it.user.click(save());

    await waitFor(() => expect(pane().getByRole('heading', { level: 2, name: 'Runbook for deploys' })).toBeInTheDocument());
    expect(sentTo(it, 'memory.update')).toEqual([{ id: 'd1', title: 'Runbook for deploys', expected_rev: 4 }]);
    expect(pane().queryByRole('form')).toBeNull();
    expect(pane().getByText('Saved.')).toBeInTheDocument();
  });

  it('sends a body as it was typed, a project that was cleared, and the flag', async () => {
    const { it } = await edit();
    await it.user.type(pane().getByLabelText('Body'), '{Enter}  - two  ');
    await it.user.selectOptions(pane().getByLabelText('Project'), 'Unscoped');
    await it.user.click(pane().getByLabelText('Standing ruling'));
    await it.user.click(save());
    await waitFor(() => expect(sentTo(it, 'memory.update')).toEqual([{ id: 'd1', body: 'Step one.\n  - two  ', project: null, standing: true, expected_rev: 4 }]));
  });

  it('says who is sent a standing doc, where the flag is set', async () => {
    const { it } = await edit();
    const flag = pane().getByLabelText('Standing ruling');
    expect(flag).toHaveAccessibleDescription(/^Every agent session in project website is sent a standing document when it starts/);
    await it.user.selectOptions(pane().getByLabelText('Project'), 'Unscoped');
    expect(flag).toHaveAccessibleDescription(/^Every agent session in every project is sent/);
  });

  it('says before anyone types that the file takes an edit back, and only of a doc that has one', async () => {
    const { it } = await edit({ ...RUNBOOK, ...FROM_FILE });
    const said = pane().getByRole('note');
    expect(said).toHaveTextContent('This document comes from C:\\notes\\runbook.md. An edit of its title or body stays until that file changes');
    expect(said).toHaveTextContent('the edit is lost');
    expect(sentTo(it, 'memory.update')).toEqual([]);
  });

  it('shows a project that is not in rotation any more', async () => {
    await edit({ ...RUNBOOK, project: 'archived-site' });
    expect(pane().getByLabelText('Project')).toHaveValue('archived-site');
  });

  it('says nothing of a file for a doc that has none', async () => {
    await edit();
    expect(pane().queryByRole('note')).toBeNull();
  });

  it('is not offered by a daemon that cannot do it', async () => {
    await openDoc(memoryDaemon(RUNBOOK, { 'core.capabilities': MEMORY_CAPABILITIES }).script);
    expect(pane().queryByRole('button', { name: 'Edit' })).toBeNull();
  });
});

describe('a memory doc that changes under its form', () => {
  it('keeps what was typed and sends nothing until it was read, then goes against the new revision', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Title'), ' mine');
    await changeElsewhere(it, server, { body: 'Step zero.' });

    await waitFor(() => expect(save()).toBeDisabled());
    expect(pane().getByLabelText('Title')).toHaveValue('Runbook mine');
    expect(pane().getByText('What you typed is still in the form, and nothing is saved.')).toBeInTheDocument();
    expect(storedNow()).toHaveTextContent('Step zero.');
    // A field nobody typed in follows it.
    expect(pane().getByLabelText('Body')).toHaveValue('Step zero.');
    await it.user.type(pane().getByLabelText('Title'), '{Control>}{Enter}{/Control}{Enter}');
    expect(sentTo(it, 'memory.update')).toEqual([]);

    await it.user.click(pane().getByRole('button', { name: READ }));
    await it.user.click(save());
    await waitFor(() => expect(sentTo(it, 'memory.update')).toEqual([{ id: 'd1', title: 'Runbook mine', expected_rev: 5 }]));
  });

  it('shows all that is stored above the yes to it, and leaves it there after', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Title'), ' mine');
    await it.user.type(pane().getByLabelText('Body'), ' Mine.');
    await changeElsewhere(it, server, { title: 'Runbook 2', body: 'Theirs.', project: null, standing: true });

    const yes = await pane().findByRole('button', { name: READ });
    for (const said of ['Runbook 2', 'Theirs.', 'Unscoped', 'Yes']) {
      const shown = within(storedNow()).getByText(said);
      expect(shown.compareDocumentPosition(yes) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
    expect(pane().getAllByRole('region', { name: 'Stored now' })).toHaveLength(1);
    await it.user.click(yes);
    expect(pane().getByLabelText('Body')).toHaveFocus();
    expect(storedNow()).toHaveTextContent('Theirs.');
    expect(pane().queryByRole('button', { name: READ })).toBeNull();
  });

  it('asks the same of a change it first hears of from the refusal', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Body'), ' Mine.');
    server.doc = { ...RUNBOOK, body: 'Theirs.', _rev: 5 };
    await it.user.click(save());

    await it.user.click(await pane().findByRole('button', { name: READ }));
    expect(pane().getByLabelText('Body')).toHaveValue('Step one. Mine.');
    expect(server.doc.body).toBe('Theirs.');
    await it.user.click(save());
    await waitFor(() => expect(server.doc?.body).toBe('Step one. Mine.'));
  });

  it('still shows what is stored when the form was closed and opened again over the change', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Title'), ' mine');
    await it.user.click(pane().getByRole('button', { name: 'Edit' }));
    await changeElsewhere(it, server, { body: 'Step zero.' });
    await waitFor(() => expect(pane().getByRole('region', { name: 'Body' })).toHaveTextContent('Step zero.'));
    await it.user.click(pane().getByRole('button', { name: 'Edit' }));
    expect(pane().getByRole('button', { name: READ })).toBeInTheDocument();
    expect(storedNow()).toHaveTextContent('Step zero.');
  });

  it('keeps an edit typed during a save, also when it is what the doc said before', async () => {
    const { script, server } = memoryDaemon();
    const update = script['memory.update'] as (params: Record<string, unknown>) => unknown;
    let answer = (): void => undefined;
    script['memory.update'] = async (params: Record<string, unknown>) => {
      await new Promise<void>((done) => (answer = done));
      return update(params);
    };
    const it = await openDoc(script);
    await it.user.click(pane().getByRole('button', { name: 'Edit' }));
    await it.user.type(pane().getByLabelText('Title'), ' mine');
    await changeElsewhere(it, server, { body: 'Step one.!' });
    await it.user.click(await pane().findByRole('button', { name: READ }));
    await it.user.click(save());
    await it.user.type(pane().getByLabelText('Body'), '{Backspace}');
    act(() => answer());
    await pane().findByText('Saved.');
    expect(pane().getByLabelText('Body')).toHaveValue('Step one.');
    await it.user.click(save());
    await waitFor(() => expect(sentTo(it, 'memory.update').at(-1)).toEqual({ id: 'd1', body: 'Step one.', expected_rev: 6 }));
  });

  it('asks nothing after a save of its own', async () => {
    const { it } = await edit();
    await it.user.type(pane().getByLabelText('Title'), ' 2');
    await it.user.click(save());
    await pane().findByText('Saved.');
    await it.user.click(pane().getByRole('button', { name: 'Edit' }));
    expect(pane().queryByRole('button', { name: READ })).toBeNull();
    await it.user.type(pane().getByLabelText('Title'), '3');
    await it.user.click(save());
    await waitFor(() => expect(sentTo(it, 'memory.update').at(-1)).toEqual({ id: 'd1', title: 'Runbook 23', expected_rev: 5 }));
  });

  it('still asks after the reader was on another screen', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Title'), ' mine');
    act(() => void (window.location.hash = '#/dashboard'));
    await waitFor(() => expect(screen.queryByRole('form', { name: 'Edit Runbook' })).toBeNull());
    server.doc = { ...RUNBOOK, body: 'Step zero.', _rev: 5 };
    act(() => void (window.location.hash = '#/memory'));
    await screen.findByRole('complementary', { name: 'Inspector' });
    expect(await pane().findByRole('button', { name: READ })).toBeInTheDocument();
    expect(pane().getByLabelText('Title')).toHaveValue('Runbook mine');
    expect(save()).toBeDisabled();
  });

  it('gives the text back when the doc is gone', async () => {
    const { it, server } = await edit();
    await it.user.type(pane().getByLabelText('Body'), ' Mine.');
    await changeElsewhere(it, server, null);
    const left = await pane().findByRole('group', { name: /^Unsent text: changes to “Runbook”/ });
    expect(left).toHaveTextContent('Step one. Mine.');
    expect(pane().queryByRole('button', { name: 'Save' })).toBeNull();
    await it.user.click(pane().getByRole('button', { name: /^Discard/ }));
    expect(pane().queryByRole('group', { name: /^Unsent text/ })).toBeNull();
  });
});

describe('a memory doc and its file', () => {
  const ANSWER = { checked: 1, refreshed: [], missing: [], failed: [], unchanged: 1, rekeyed: [], rekey_blocked: [] };
  const fromFile = { ...RUNBOOK, ...FROM_FILE };

  it.each([
    ['the text of the file', { ...ANSWER, refreshed: [{ id: 'd1', source: null }], unchanged: 0 }, 'The file had changed. The document was given its text.'],
    ['no change', ANSWER, /^The file did not change/],
    ['a file that is not there', { ...ANSWER, missing: [{ id: 'd1', source: null, origin_path: '\\\\?\\C:\\notes\\runbook.md' }] }, 'C:\\notes\\runbook.md could not be read. The document stays as it was.'],
    [
      'a file without text',
      { ...ANSWER, unchanged: 0, failed: [{ id: 'd1', source: null, origin_path: '\\\\?\\C:\\notes\\runbook.md', reason: 'it has no text' }] },
      'C:\\notes\\runbook.md was not taken: it has no text. The document stays as it was.',
    ],
  ])('is read again on its own, and says %s', async (_, answer, said) => {
    const it = await openDoc(memoryDaemon(fromFile, { 'memory.refresh': answer }).script);
    await it.user.click(pane().getByRole('button', { name: 'Refresh from its file' }));
    expect(await pane().findByText(said)).toBeInTheDocument();
    expect(sentTo(it, 'memory.refresh')).toEqual([{ id: 'd1' }]);
  });

  it('says why when it was refused', async () => {
    const it = await openDoc(memoryDaemon(fromFile, { 'memory.refresh': fails('internal', 'the disk is full') }).script);
    await it.user.click(pane().getByRole('button', { name: 'Refresh from its file' }));
    expect(await pane().findByText(/the disk is full/)).toBeInTheDocument();
  });

  it('is not read again when it has none', async () => {
    await openDoc(memoryDaemon().script);
    expect(pane().queryByRole('button', { name: 'Refresh from its file' })).toBeNull();
  });
});
