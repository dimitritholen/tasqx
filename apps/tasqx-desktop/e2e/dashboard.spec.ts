import { expect, test, scratchApp } from './harness';

/** The dashboard: six counts, the working set and the event tail, all live. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'Write the brief', '!H'); // #1 pending
  seed.cli('add', 'Ship the build'); // #2 active
  seed.cli('start', '2');
  seed.cli('add', 'Renew the cert', 'due:yesterday'); // #3 overdue
  seed.cli('add', 'Wait for the brief'); // #4 blocked by #1
  seed.cli('dep', '4', '1');
  seed.cli('add', 'Maybe add dark mode', '--triage'); // #5 triage
  seed.cli('add', 'Tidy the inbox'); // #6 done
  seed.cli('done', '6');
});

function card(page: import('@playwright/test').Page, label: string) {
  return page.getByRole('button', { name: new RegExp(`^\\d+ ${label}$`) });
}

test('the cards count the store as the daemon reports it', async ({ page }) => {
  await world.app.open(page);
  await expect(card(page, 'Open')).toHaveAccessibleName('3 Open');
  await expect(card(page, 'Active')).toHaveAccessibleName('1 Active');
  await expect(card(page, 'Overdue')).toHaveAccessibleName('1 Overdue');
  await expect(card(page, 'Blocked')).toHaveAccessibleName('1 Blocked');
  await expect(card(page, 'Triage')).toHaveAccessibleName('1 Triage');
  await expect(card(page, 'Completed, last 7 days')).toHaveAccessibleName('1 Completed, last 7 days');
});

test('the working set lists the @working tasks and nothing else', async ({ page }) => {
  await world.app.open(page);
  const grid = page.getByRole('grid', { name: 'Working set' });
  for (const title of ['Write the brief', 'Ship the build', 'Renew the cert']) {
    await expect(grid.getByRole('row').filter({ hasText: title })).toBeVisible();
  }
  for (const title of ['Wait for the brief', 'Maybe add dark mode', 'Tidy the inbox']) {
    await expect(grid.getByRole('row').filter({ hasText: title })).toHaveCount(0);
  }
});

test('a card walks into Tasks on its own filter', async ({ page }) => {
  await world.app.open(page);
  await card(page, 'Blocked').click();
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await expect(page.getByLabel('Filter')).toHaveValue('@blocked');
  const grid = page.getByRole('grid', { name: 'Tasks' });
  await expect(grid.getByRole('row').filter({ hasText: 'Wait for the brief' })).toBeVisible();
  await expect(grid.getByRole('row').filter({ hasText: 'Write the brief' })).toHaveCount(0);
});

test('a click opens a row in place, and Enter opens it in the pane (D307)', async ({ page }) => {
  await world.app.open(page);
  const row = page.getByRole('grid', { name: 'Working set' }).getByRole('row').filter({ hasText: 'Write the brief' });
  await row.click();
  await expect(row).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
  await row.press('Enter');
  await expect(
    page.getByRole('complementary', { name: 'Inspector' }).getByRole('heading', { name: 'Write the brief' }),
  ).toBeVisible();
});

test('recent activity shows the event tail, newest first', async ({ page }) => {
  await world.app.open(page);
  const items = page.getByRole('region', { name: 'Recent activity' }).getByRole('listitem');
  // The seed's last write is `done 6`, its first `init alpha`.
  await expect(items.first()).toContainText('done');
  await expect(items.last()).toContainText('create');
  await expect(items.filter({ hasText: /start\s*#2/ })).toHaveCount(1);
});

// Task #104: a task not on the loaded page is named by the first 8 characters
// of its UUIDv7, which are its timestamp, so every such row reads the same.
// #6 is done, so the working set never loads its row.
test('recent activity names every task by its short id', async ({ page }) => {
  await world.app.open(page);
  const done = page.getByRole('region', { name: 'Recent activity' }).getByRole('listitem').filter({ hasText: /done/ });
  // Healthy setup: the tail has loaded, and the seed's `done 6` is on it.
  await expect(done).toHaveCount(1);

  test.fail(true, 'task #104: an off-page task is named by its uuid prefix');
  await expect(done).toContainText(/done\s*#6/);
});

test('a task the CLI adds behind the app arrives without a refresh', async ({ page }) => {
  await world.app.open(page);
  const grid = page.getByRole('grid', { name: 'Working set' });
  await expect(grid.getByRole('row').filter({ hasText: 'Write the brief' })).toBeVisible();
  world.app.cli('add', 'Added behind your back');
  await expect(grid.getByRole('row').filter({ hasText: 'Added behind your back' })).toBeVisible();
  await expect(card(page, 'Open')).toHaveAccessibleName('4 Open');
});
