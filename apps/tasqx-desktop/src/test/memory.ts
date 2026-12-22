import { act, screen, waitFor, within } from '@testing-library/react';

import type { MemoryDoc } from '../api/types';
import { baselineScript, live } from './harness';
import type { Harness } from './harness';
import { fails, MEMORY_FILES_CAPABILITIES, memoryDoc, memoryListRow, taskList } from './scripted';
import type { Script } from './scripted';

/** What the tests of the Memory screen's own docs share: a daemon with one doc that can change under the screen. */

export const RUNBOOK = memoryDoc({ id: 'd1', title: 'Runbook', body: 'Step one.', project: 'website', source: 'site/docs/runbook.md', _rev: 4 });
export const FROM_FILE: Partial<MemoryDoc> = { origin_path: '\\\\?\\C:\\notes\\runbook.md', origin_mtime: 1, origin_size: 9 };

export const pane = () => within(screen.getByRole('complementary', { name: 'Inspector' }));

/** A daemon whose copy of the doc the test can move; a null one was removed. */
export function memoryDaemon(doc: MemoryDoc = RUNBOOK, overrides: Script = {}): { script: Script; server: { doc: MemoryDoc | null } } {
  const server: { doc: MemoryDoc | null } = { doc };
  const read = () => server.doc ?? fails('not_found', 'no memory doc');
  const script = baselineScript(taskList([]), {
    'core.capabilities': MEMORY_FILES_CAPABILITIES,
    'project.list': { count: 1, store_empty: false, projects: [{ id: 'p1', name: 'website', description: null, open: 0, done: 0, archived: null, created: doc.created, modified: doc.modified, _rev: 1 }] },
    'memory.list': () => ({ count: 1, total: 1, next_offset: null, docs: server.doc === null ? [] : [memoryListRow({ id: 'd1', title: server.doc.title })] }),
    'memory.get': read,
    'link.list': { count: 0, total: 0, next_offset: null, links: [] },
    'memory.update': ({ expected_rev, ...changes }: Record<string, unknown>) => {
      const now = server.doc;
      if (now === null) return read();
      if (expected_rev !== now._rev) return fails('conflict', 'the revision is another');
      server.doc = { ...now, ...changes, _rev: now._rev + 1 };
      return { ...server.doc };
    },
    ...overrides,
  });
  return { script, server };
}

/** The Memory screen, with the doc open beside the list. */
export async function openDoc(script: Script): Promise<Harness> {
  const it = await live(script, '#/memory');
  await it.user.click(await screen.findByText('Runbook'));
  await waitFor(() => expect(pane().getByRole('heading', { level: 2, name: 'Runbook' })).toBeInTheDocument());
  return it;
}

/** The doc is changed by someone else, and the app hears of it. */
export async function changeElsewhere(it: Harness, server: { doc: MemoryDoc | null }, changes: Partial<MemoryDoc> | null): Promise<void> {
  server.doc = changes === null || server.doc === null ? null : { ...server.doc, ...changes, _rev: server.doc._rev + 1 };
  const reads = it.transport.countOf('memory.get');
  act(() => it.transport.pushEvent({ op: changes === null ? 'remove' : 'update', entity: 'memory', entity_id: 'd1', _rev: server.doc?._rev ?? 9 }));
  await waitFor(() => expect(it.transport.countOf('memory.get')).toBeGreaterThan(reads));
}

export const sentTo = (it: Harness, method: string) => it.transport.calls.filter((call) => call.method === method).map(({ params }) => params);
