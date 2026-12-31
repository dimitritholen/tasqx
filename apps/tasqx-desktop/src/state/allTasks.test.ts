import type { ApiClient } from '../api/client';
import { taskList, taskRow } from '../test/scripted';
import { readListed } from './bulk';
import { loadCharts } from './chartSet';

/** A daemon that says the same next page for ever. */
function stuck() {
  const request = vi.fn(async () => {
    if (request.mock.calls.length > 5) throw new Error('it goes on for ever');
    return taskList([taskRow({ short_id: request.mock.calls.length })], { total: 9, next_offset: 1 });
  });
  return { request } as unknown as ApiClient;
}

it('a page that says it is its own next one is the last, for the selection and for the charts', async () => {
  expect(await readListed(stuck(), { filter: 'all', sort: [] })).toHaveLength(2);
  expect((await loadCharts(stuck(), null, true)).tasks).toHaveLength(2);
});
