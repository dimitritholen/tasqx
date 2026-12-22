import { act, screen, waitFor, within } from '@testing-library/react';
import { vi } from 'vitest';

import * as platform from '../platform';
import { live } from '../test/harness';
import { memoryDaemon, sentTo } from '../test/memory';
import { fails, MEMORY_CAPABILITIES, MEMORY_FILES_CAPABILITIES } from '../test/scripted';
import type { Script } from '../test/scripted';

const IMPORTED = {
  imported: 8,
  replaced: 1,
  unchanged: 4,
  docs: [],
  replaced_docs: [{ id: 'd1', source: 'notes/runbook.md', previous_title: 'Runbook' }],
  aliases_skipped: [{ source: 'notes/a.md', via: ['notes/b.md'] }],
};

const button = (name: string) => screen.getByRole('button', { name });
const path = () => screen.getByLabelText('Folder or .md file');

async function open(overrides: Script = {}) {
  const it = await live(memoryDaemon(undefined, overrides).script, '#/memory');
  await screen.findByText('Runbook');
  return it;
}

async function opened(overrides: Script = {}) {
  const it = await open(overrides);
  await it.user.click(button('Import files'));
  return it;
}

describe('importing a folder of markdown', () => {
  afterEach(() => void vi.restoreAllMocks());

  it('sends the path for the daemon to read, and says what was added, changed and skipped', async () => {
    const it = await opened({ 'memory.import': IMPORTED });
    expect(path()).toHaveFocus();
    await it.user.type(path(), ' C:/notes ');
    await it.user.click(button('Import'));

    expect(await screen.findByText('3 added, 1 changed, 5 skipped')).toBeInTheDocument();
    expect(sentTo(it, 'memory.import')).toEqual([{ path: 'C:/notes' }]);
    expect(screen.getByText('Skipped: 4 already in memory with the same text, 1 is a link to a file that was read.')).toBeInTheDocument();
    expect(screen.queryByRole('form', { name: 'Import files' })).toBeNull();
    await it.user.click(button('notes/runbook.md'));
    await waitFor(() => expect(sentTo(it, 'memory.get')).toContainEqual({ id: 'd1' }));
    await it.user.click(button('Close'));
    expect(screen.queryByText('3 added, 1 changed, 5 skipped')).toBeNull();
  });

  it('sends the project that was chosen', async () => {
    const it = await opened({ 'memory.import': IMPORTED });
    await it.user.type(path(), '/notes');
    await it.user.selectOptions(within(screen.getByRole('form', { name: 'Import files' })).getByLabelText('Project'), 'website');
    await it.user.click(button('Import'));
    await waitFor(() => expect(sentTo(it, 'memory.import')).toEqual([{ path: '/notes', project: 'website' }]));
  });

  it('names the files that failed, says nothing was imported and keeps the path', async () => {
    const failed = [{ path: '\\\\?\\C:\\notes\\bad.md', reason: 'it is not text in UTF-8' }];
    const it = await opened({ 'memory.import': fails('bad_request', '1 file cannot be read', { failed }) });
    await it.user.type(path(), 'C:/notes');
    await it.user.click(button('Import'));
    expect(await screen.findByText('Nothing was imported, because of this file:')).toBeInTheDocument();
    expect(screen.getByText('C:\\notes\\bad.md: it is not text in UTF-8')).toBeInTheDocument();
    expect(path()).toHaveValue('C:/notes');
  });

  it('shows every file that failed, however many there are', async () => {
    const failed = Array.from({ length: 23 }, (_, at) => ({ path: `/notes/${at}.md`, reason: 'it was not found' }));
    const it = await opened({ 'memory.import': fails('bad_request', '23 files cannot be read', { failed }) });
    await it.user.type(path(), '/notes{Enter}');
    expect(await screen.findByText('Nothing was imported, because of these 23 files:')).toBeInTheDocument();
    expect(screen.queryByText('/notes/22.md: it was not found')).toBeNull();
    await it.user.click(button('Show all 23'));
    expect(screen.getByText('/notes/22.md: it was not found')).toBeInTheDocument();
    expect(button('Show the first 20')).toHaveFocus();
  });

  it('says any other refusal in the words of the daemon', async () => {
    const it = await opened({ 'memory.import': fails('bad_request', 'more than 2000 files') });
    await it.user.type(path(), 'C:/notes{Enter}');
    expect(await screen.findByText(/more than 2000 files/)).toBeInTheDocument();
  });

  it.each([
    ['no such method', MEMORY_CAPABILITIES],
    ['one that takes no path', { ...MEMORY_FILES_CAPABILITIES, params: { ...MEMORY_FILES_CAPABILITIES.params, 'memory.import': ['docs'] } }],
  ])('is not offered by a daemon with %s', async (_, capabilities) => {
    await open({ 'core.capabilities': capabilities });
    expect(screen.queryByRole('button', { name: 'Import files' })).toBeNull();
    expect(button('Add document')).toBeInTheDocument();
  });

  it('has a folder dialog in the desktop window only', async () => {
    await opened();
    expect(screen.queryByRole('button', { name: 'Choose folder…' })).toBeNull();
  });

  it('takes the folder of the dialog, and keeps the path when that is closed or cannot open', async () => {
    const it = await opened();
    vi.spyOn(platform, 'isTauri').mockReturnValue(true);
    const dialog = vi.spyOn(platform, 'pickFolder').mockResolvedValueOnce('C:\\notes').mockResolvedValueOnce(null).mockRejectedValueOnce('no portal');
    await it.user.type(path(), 'x');
    await it.user.click(button('Choose folder…'));
    await waitFor(() => expect(path()).toHaveValue('C:\\notes'));
    expect(path()).toHaveFocus();
    await it.user.click(button('Choose folder…'));
    await waitFor(() => expect(dialog).toHaveBeenCalledTimes(2));
    expect(path()).toHaveValue('C:\\notes');
    await it.user.click(button('Choose folder…'));
    expect(await screen.findByText('The folder dialog could not be opened: no portal. Type the path instead.')).toBeInTheDocument();
    expect(path()).toHaveValue('C:\\notes');
    await it.user.type(path(), '2');
    expect(screen.queryByText(/^The folder dialog could not be opened/)).toBeNull();
  });

  it('gives the focus back to its button when the dialog is closed, wherever that left it', async () => {
    const it = await opened();
    vi.spyOn(platform, 'isTauri').mockReturnValue(true);
    let close: (path: string | null) => void = () => undefined;
    const dialog = vi.spyOn(platform, 'pickFolder').mockImplementation(() => new Promise((done) => (close = done)));
    await it.user.type(path(), 'x');
    await it.user.click(button('Choose folder…'));
    await it.user.click(button('Choose folder…'));
    expect(dialog).toHaveBeenCalledTimes(1);
    act(() => (document.activeElement as HTMLElement).blur());
    await act(async () => close(null));
    expect(button('Choose folder…')).toHaveFocus();
  });

  it('keeps the form that was opened anew after its import was let go', async () => {
    let answer: (result: unknown) => void = () => undefined;
    const it = await opened({ 'memory.import': () => new Promise((done) => (answer = done)) });
    await it.user.type(path(), '/notes{Enter}');
    await it.user.click(button('Cancel'));
    await it.user.click(button('Import files'));
    await it.user.type(path(), '/notes');
    act(() => answer(IMPORTED));
    expect(await screen.findByText('3 added, 1 changed, 5 skipped')).toBeInTheDocument();
    expect(path()).toHaveValue('/notes');
  });

  it('reads the open doc again: an import can tie it to its file without changing it', async () => {
    const it = await open({ 'memory.import': IMPORTED });
    await it.user.click(screen.getByText('Runbook'));
    await waitFor(() => expect(it.transport.countOf('memory.get')).toBe(1));
    await it.user.click(button('Import files'));
    await it.user.type(path(), '/notes{Enter}');
    await waitFor(() => expect(it.transport.countOf('memory.get')).toBe(2));
  });
});

describe('reading every imported file again', () => {
  const NONE = { checked: 0, refreshed: [], missing: [], failed: [], unchanged: 0, rekeyed: [], rekey_blocked: [] };

  it('says what changed and which files were not found', async () => {
    const it = await open({
      'memory.refresh': { ...NONE, checked: 4, unchanged: 2, refreshed: [{ id: 'd1', source: 'notes/runbook.md' }], missing: [{ id: 'd2', source: null, origin_path: '/notes/old.md' }] },
    });
    await it.user.click(button('Refresh from files'));
    expect(await screen.findByText('1 changed, 2 the same, 1 not found, of 4 from a file.')).toBeInTheDocument();
    expect(sentTo(it, 'memory.refresh')).toEqual([{}]);
    expect(button('notes/runbook.md')).toBeInTheDocument();
    expect(button('/notes/old.md')).toBeInTheDocument();
  });

  it('names the files without text, whose documents stay', async () => {
    const it = await open({ 'memory.refresh': { ...NONE, checked: 1, failed: [{ id: 'd2', source: null, origin_path: '/notes/empty.md', reason: 'it has no text' }] } });
    await it.user.click(button('Refresh from files'));
    expect(await screen.findByText('0 changed, 0 the same, 1 not taken, of 1 from a file.')).toBeInTheDocument();
    expect(button('/notes/empty.md').closest('li')).toHaveTextContent('/notes/empty.md: it has no text');
  });

  it('says so when no doc came from a file', async () => {
    const it = await open({ 'memory.refresh': NONE });
    await it.user.click(button('Refresh from files'));
    expect(await screen.findByText('No document in memory was imported from a file.')).toBeInTheDocument();
  });

  it('is not offered by a daemon that cannot', async () => {
    await open({ 'core.capabilities': MEMORY_CAPABILITIES });
    expect(screen.queryByRole('button', { name: 'Refresh from files' })).toBeNull();
  });
});
