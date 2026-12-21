import { randomUUID } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { expect, scratchApp, test } from './harness';

/** What time alone changes on the dashboard, where the daemon has more to say than one page (D328). */

const world = scratchApp((seed) => {
  seed.cliAt(2, 'add', 'Already done');
  seed.cliAt(1, 'done', '1');
});

test('the first of 101 completions dated ahead is counted when its time comes, though it is on the second page', async ({ page }) => {
  const first = Date.now() + 9000;
  const tasks = Array.from({ length: 101 }, (_, at) => ({
    id: randomUUID(),
    short_id: at + 2,
    title: at === 100 ? 'The first of them' : `Later ${at}`,
    status: 'done',
    priority: at === 100 ? 'L' : 'H',
    created: new Date(first - 86_400_000).toISOString(),
    completed: new Date(at === 100 ? first : first + 1_200_000).toISOString(),
  }));
  const file = join(world.app.daemon.scratch, 'ahead.json');
  writeFileSync(file, JSON.stringify(tasks));
  world.app.cli('import', file);
  const paged = world.app.json<{ next_offset: number; tasks: { title: string }[] }>('list', 'completed.after:now');
  expect(paged.next_offset).toBe(100);
  expect(paged.tasks.map((task) => task.title)).not.toContain('The first of them');

  await world.app.open(page);
  const done = page.getByRole('button', { name: /^\d+ Done, last 7 days$/ });
  await expect(done).toHaveAccessibleName('1 Done, last 7 days');
  await expect(done).toHaveAccessibleName('2 Done, last 7 days', { timeout: 15_000 });
  await expect(page.getByRole('region', { name: 'Done per day' }).getByRole('slider')).toHaveAccessibleName(/ 1 today$/);
});
