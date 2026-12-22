import type { ApiClient } from '../api/client';
import { toApiError } from '../api/envelope';
import type { Link, LinkListResult, MemoryDoc, MemoryListResult, MemorySearchResult } from '../api/types';
import { applyMemoryFilters, MEMORY_PAGE, rowFromHit, rowFromListRow, type MemoryFilters } from './memory';
import type { MemoryTaskHost } from './memoryTask';
import type { MemoryResults } from './store';

/** What the Memory screen reads: its list, and what is open beside it. */

type Found = Omit<MemoryResults, 'filters'>;

const NONE: Found = { rows: [], matched: null, storeEmpty: false };

/** `memory.list`, documents only: annotations surface from a search hit, so without a query there are none to list. */
async function browse(client: ApiClient, { kind, project, standing }: MemoryFilters): Promise<Found> {
  if (kind === 'annotation') return NONE;
  const result = await client.request<MemoryListResult>('memory.list', {
    limit: MEMORY_PAGE,
    offset: 0,
    ...(project !== null ? { project } : {}),
    ...(standing !== 'all' ? { standing: standing === 'standing' } : {}),
  });
  return { ...NONE, rows: result.docs.map(rowFromListRow), storeEmpty: result.total === 0 && project === null && standing === 'all' };
}

async function search(client: ApiClient, query: string, project: string | null): Promise<Found> {
  const result = await client.request<MemorySearchResult>('memory.search', { query, limit: MEMORY_PAGE, ...(project !== null ? { project } : {}) });
  return { ...NONE, rows: result.hits.map(rowFromHit), matched: result.matched };
}

/** `memory.search` when there is a query, `memory.list` to browse. */
export async function readMemory(client: ApiClient, filters: MemoryFilters): Promise<MemoryResults> {
  const query = filters.query.trim();
  const found = await (query === '' ? browse(client, filters) : search(client, query, filters.project));
  return { ...found, rows: applyMemoryFilters(found.rows, filters), filters };
}

/** The explicit links of an item, or null when they could not be read: an endpoint may not have them yet (D160). */
export async function readLinks(client: ApiClient, ref: string): Promise<Link[] | null> {
  try {
    return (await client.request<LinkListResult>('link.list', { ref, limit: 20 })).links;
  } catch {
    return null;
  }
}

/**
 * After an event, the document open in Memory and its links, or the links of
 * the open annotation, whose task `MemoryTask` reads. What is shown stays
 * until the answer is in, and a document that is gone stays to be read.
 */
export async function refreshOpenItem(host: MemoryTaskHost): Promise<void> {
  const { memorySelection: open, memoryDetail } = host.read();
  const client = host.client();
  if (open === null || client === null || memoryDetail.loading || memoryDetail.error !== null) return;
  const put = (patch: Partial<typeof memoryDetail.data>): void => {
    const { memorySelection, memoryDetail: now } = host.read();
    if (memorySelection?.id === open.id) host.detail({ data: { ...now.data, ...patch } });
  };
  try {
    const doc = open.kind === 'doc' ? { doc: await client.request<MemoryDoc>('memory.get', { id: open.id }), gone: false } : {};
    const links = await readLinks(client, `${open.kind === 'doc' ? 'memory' : 'annotation'}:${open.id}`);
    put({ ...doc, ...(links === null ? {} : { links }) });
  } catch (err) {
    if (toApiError(err).code === 'not_found') put({ gone: true });
  }
}
