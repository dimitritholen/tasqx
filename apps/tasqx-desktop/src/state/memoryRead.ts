import type { ApiClient } from '../api/client';
import type { MemoryListResult, MemorySearchResult } from '../api/types';
import { applyMemoryFilters, MEMORY_PAGE, rowFromHit, rowFromListRow, type MemoryFilters } from './memory';
import type { MemoryResults } from './store';

/** What the Memory screen lists. What is open beside it is `OpenMemory`'s. */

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
