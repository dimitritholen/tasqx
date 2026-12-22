import { act, screen, waitFor } from '@testing-library/react';

import { DEFAULT_GRAPH_FILTERS, DEFAULT_GRAPH_REQUEST } from '../state/graph';
import { applyChange, emptyViews, MemoryViewsStorage, serializeViews, setViewsStorage } from '../state/graphViews';
import type { GraphView, ViewsChange } from '../state/graphViews';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { GRAPH_CAPABILITIES, graphNode, graphResult, taskList, taskRow } from '../test/scripted';

/** What the reader must know of the views file (D350), whatever screen is up when it is known. */

const view = (name: string): GraphView => ({
  project: null,
  name,
  request: { ...DEFAULT_GRAPH_REQUEST, root: 1 },
  filters: DEFAULT_GRAPH_FILTERS,
  pins: {},
  camera: null,
  layout: 'forceatlas2',
});

/** A views file whose moves aside and writes the test lets go, or refuses. */
class HeldStorage extends MemoryViewsStorage {
  readonly held: { go: () => void; refuse: (err: Error) => void }[] = [];
  holds: 'change' | 'quarantine' | null = null;

  private hold(): Promise<void> {
    return new Promise((go, refuse) => this.held.push({ go, refuse }));
  }

  override async change(change: ViewsChange): Promise<string> {
    if (this.holds === 'change') await this.hold();
    return super.change(change);
  }

  override async quarantine(seen: string): Promise<string | null> {
    if (this.holds === 'quarantine') await this.hold();
    return super.quarantine(seen);
  }
}

const BACKUP = 'moved aside to graph-views.json.corrupt-1.bak';
const options = () => screen.getAllByRole('option').map((option) => option.textContent);

async function graph(text: string | null, holds: HeldStorage['holds'] = null): Promise<{ it: Harness; storage: HeldStorage }> {
  const storage = new HeldStorage(text);
  storage.holds = holds;
  setViewsStorage(storage);
  const script = { 'core.capabilities': GRAPH_CAPABILITIES, 'graph.query': graphResult('task:u1', [graphNode('task:u1', { label: 'Root', short_id: 1 })], []) };
  const it = await live(baselineScript(taskList([taskRow({ short_id: 1 })]), script), '#/graph?root=1');
  await screen.findByLabelText('View name');
  return { it, storage };
}

async function leave(): Promise<void> {
  act(() => void (window.location.hash = '#/reports'));
  await waitFor(() => expect(screen.queryByLabelText('View name')).toBeNull());
}

async function comeBack(): Promise<void> {
  act(() => void (window.location.hash = '#/graph?root=1'));
  await screen.findByLabelText('View name');
}

async function save(it: Harness, name: string): Promise<void> {
  await it.user.type(screen.getByLabelText('View name'), name);
  await it.user.click(screen.getByRole('button', { name: 'Save view' }));
}

/** The file with one view that is on offer, damaged since, and a save that is held after the move aside. */
async function saving() {
  const { it, storage } = await graph(serializeViews(applyChange(emptyViews(), { put: [view('Old')] })), 'change');
  await screen.findByRole('option', { name: 'Old' });
  storage.text = 'damaged since';
  await save(it, 'Mine');
  await waitFor(() => expect(storage.held).toHaveLength(1));
  return { it, storage };
}

it('the backup of a file that a save found damaged is still named after the screen was left', async () => {
  const { it, storage } = await saving();
  await leave();
  await comeBack();
  await act(async () => storage.held[0]!.go());
  expect(await screen.findByRole('option', { name: 'Mine' })).toBeInTheDocument();
  expect(options()).not.toContain('Old');
  expect(screen.getByRole('alert')).toHaveTextContent(BACKUP);

  await it.user.click(screen.getByRole('button', { name: 'Dismiss' }));
  await leave();
  await comeBack();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('a write that fails after the move aside says both, and offers what the file holds', async () => {
  const { storage } = await saving();
  await act(async () => storage.held[0]!.refuse(new Error('disk is read-only')));
  const alert = await screen.findByRole('alert');
  await waitFor(() => expect(alert).toHaveTextContent('could not be written: disk is read-only'));
  expect(alert).toHaveTextContent(BACKUP);
  expect(options()).not.toContain('Old');
});

it('a write that fails while another screen is shown is said on return', async () => {
  const { it, storage } = await graph(null, 'change');
  await save(it, 'Mine');
  await waitFor(() => expect(storage.held).toHaveLength(1));
  await leave();
  await act(async () => storage.held[0]!.refuse(new Error('disk is full')));
  await comeBack();
  expect(await screen.findByRole('alert')).toHaveTextContent('could not be written: disk is full');
});

it('a file found damaged by the first read is reported when the screen was left during it', async () => {
  const { storage } = await graph('damaged', 'quarantine');
  await waitFor(() => expect(storage.held).toHaveLength(1));
  await leave();
  await act(async () => storage.held[0]!.go());
  await comeBack();
  expect(await screen.findByRole('alert')).toHaveTextContent(BACKUP);
});

it('names every backup until they are dismissed, and an error only until a write works', async () => {
  const { it, storage } = await saving();
  await act(async () => storage.held[0]!.refuse(new Error('disk is full')));
  storage.holds = null;
  storage.text = 'damaged again';
  await it.user.click(screen.getByRole('button', { name: 'Save view' }));
  const alert = await screen.findByRole('alert');
  await waitFor(() => expect(alert).toHaveTextContent('corrupt-2.bak'));
  expect(alert).toHaveTextContent('corrupt-1.bak');
  await waitFor(() => expect(alert).not.toHaveTextContent('disk is full'));
});
