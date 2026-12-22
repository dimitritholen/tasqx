import { expect, test, scratchApp } from './harness';

/** The dashboard: six tiles, the working set, the panels and the event tail, all live. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'Write the brief', '!H'); // #1 pending
  seed.cli('add', 'Ship the build'); // #2 active
  seed.cli('start', '2');
  seed.cli('add', 'Renew the cert', 'due:yesterday'); // #3 overdue
  // A date with no time is not late on that day (UTC), by the daemon's rule.
  seed.cli('add', 'Wait for the brief'); // #4 blocked by #1
  seed.cli('dep', '4', '1');
  seed.cli('add', 'Maybe add dark mode', '--triage'); // #5 triage
  seed.cli('add', 'Tidy the inbox', `due:${new Date().toISOString().slice(0, 10)}`); // #6 done
  // A proposal that waits for a task is blocked in no list, tile or badge (D238).
  seed.cli('add', 'Maybe automate it', '--triage'); // #7
  seed.cli('dep', '7', '1');
  seed.cli('done', '6');
});

function card(page: import('@playwright/test').Page, label: string) {
  return page.getByRole('button', { name: new RegExp(`^\\d+ ${label}$`) });
}

test('the cards count the store as the daemon reports it', async ({ page }) => {
  await world.app.open(page);
  await expect(card(page, 'Open')).toHaveAccessibleName('4 Open');
  await expect(card(page, 'Running')).toHaveAccessibleName('1 Running');
  await expect(card(page, 'Overdue')).toHaveAccessibleName('1 Overdue');
  await expect(card(page, 'Blocked')).toHaveAccessibleName('1 Blocked');
  await expect(card(page, 'Triage')).toHaveAccessibleName('2 Triage');
  await expect(card(page, 'Done, last 7 days')).toHaveAccessibleName('1 Done, last 7 days');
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

test('every tile opens a list of exactly the tasks it counted', async ({ page }) => {
  for (const label of ['Open', 'Running', 'Overdue', 'Blocked', 'Triage', 'Done, last 7 days']) {
    await world.app.open(page);
    const tile = card(page, label);
    await expect(tile).toBeVisible();
    const counted = Number((await tile.getAttribute('aria-label'))!.split(' ')[0]);
    await tile.click();
    const grid = page.getByRole('grid', { name: label === 'Triage' ? 'Proposals' : 'Tasks' });
    if (label === 'Triage') await expect(grid.getByRole('row')).toHaveCount(counted + 1);
    else await expect(grid).toHaveAttribute('aria-rowcount', String(counted + 1));
  }
});

test('a project bar counts its open work and opens it', async ({ page }) => {
  await world.app.open(page);
  const bar = page.getByRole('region', { name: 'Projects' }).getByRole('link', { name: /^alpha/ });
  await expect(bar).toHaveAccessibleName(/^alpha ?: 4 open tasks, 1 blocked, 1 late$/);
  await bar.click();
  await expect(page.getByRole('grid', { name: 'Tasks' })).toHaveAttribute('aria-rowcount', '5');
});

test('at 1280x800 the queue is short and done per day is in sight', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await world.app.open(page);
  const chart = page.getByRole('region', { name: 'Done per day' }).getByRole('slider');
  await expect(chart).toBeVisible();
  const box = (await chart.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(800);
  await expect(page.getByRole('link', { name: /^All \d+ tasks →$/ })).toBeVisible();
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

test('the activity shows the event tail, newest first', async ({ page }) => {
  await world.app.open(page);
  const items = page.getByRole('region', { name: 'Activity' }).getByRole('listitem');
  // The seed's last write is `done 6`, its first `init alpha`.
  await expect(items.first()).toContainText('Done');
  await expect(items.last()).toContainText('Created project alpha');
  await expect(items.filter({ hasText: 'Started #2' })).toHaveCount(1);
});

// Task #104: a task not on the loaded page was named by the first 8 characters
// of its UUIDv7, which are its timestamp, so every such row read the same.
// #6 is done, so the working set never loads its row.
test('the activity names every task by its short id', async ({ page }) => {
  await world.app.open(page);
  const activity = page.getByRole('region', { name: 'Activity' });
  await expect(activity.getByRole('listitem').filter({ hasText: 'Done #6' })).toHaveCount(1);
  await expect(activity.getByRole('listitem').filter({ hasText: /a task|[0-9a-f]{8}/ })).toHaveCount(0);
});

test('no activity sentence prints over its neighbour at any size', async ({ page }) => {
  for (const [width, height] of [[1280, 800], [1024, 700], [640, 480]] as const) {
    await page.setViewportSize({ width, height });
    await world.app.open(page);
    const row = page.getByRole('region', { name: 'Activity' }).getByRole('listitem').first();
    await row.scrollIntoViewIfNeeded();
    const text = (await row.locator('.activity-text').boundingBox())!;
    const time = (await row.locator('time').boundingBox())!;
    expect(text.x + text.width).toBeLessThanOrEqual(time.x);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  }
});

// From here on the tests change the store the others share.
test('a date due today is late nowhere, and a time that passes is late everywhere without an event', async ({ page }) => {
  world.app.cli('add', 'Due today, no time', `due:${new Date().toISOString().slice(0, 10)}`, 'project:alpha');
  const soon = new Date(Date.now() + 6000).toISOString();
  world.app.cli('add', 'Due in a moment', `due:${soon}`, 'project:alpha');
  await world.app.open(page);
  const bar = page.getByRole('region', { name: 'Projects' }).getByRole('link', { name: /^alpha/ });
  await expect(card(page, 'Overdue')).toHaveAccessibleName('1 Overdue');
  await expect(bar).toHaveAccessibleName(/1 late$/);
  await expect(card(page, 'Overdue')).toHaveAccessibleName('2 Overdue', { timeout: 15_000 });
  await expect(bar).toHaveAccessibleName(/2 late$/);
  await expect(page.getByRole('link', { name: 'Dashboard, 2 overdue' })).toBeVisible();
  await expect(page.locator('.due-late')).toHaveCount(2);
  await card(page, 'Overdue').click();
  await expect(page.getByRole('grid', { name: 'Tasks' })).toHaveAttribute('aria-rowcount', '3');
  for (const id of ['8', '9']) world.app.cli('cancel', id);
});

test('a completion dated ahead is counted once its time has come, without an event', async ({ page }) => {
  await world.app.open(page);
  const done = card(page, 'Done, last 7 days');
  const before = parseInt((await done.getAttribute('aria-label')) ?? '', 10);
  const chart = page.getByRole('region', { name: 'Done per day' }).getByRole('slider');
  const today = Number(/(\d+) today$/.exec((await chart.getAttribute('aria-label')) ?? '')?.[1]);
  const id = String(world.app.json<{ short_id: number }>('add', 'Done on a clock ahead').short_id);
  world.app.daemon.cli(['done', id], { env: { TASQX_NOW: new Date(Date.now() + 6000).toISOString() } });
  await expect(page.getByRole('region', { name: 'Activity' })).toContainText(`Done #${id}`);
  await expect(done).toHaveAccessibleName(`${before} Done, last 7 days`);
  await expect(done).toHaveAccessibleName(`${before + 1} Done, last 7 days`, { timeout: 15_000 });
  await expect(chart).toHaveAccessibleName(new RegExp(` ${today + 1} today$`));
  world.app.cli('reopen', id);
  world.app.cli('cancel', id);
});

test('a running row of Tasks is on the card when the counts cannot be read', async ({ page }) => {
  world.app.cli('stop', '2');
  await world.app.open(page, '#/tasks');
  await expect(page.getByRole('row', { name: /Ship the build/ })).toBeVisible();
  await expect(page.locator('.running-card')).toHaveCount(0);
  await page.route((url) => url.pathname === '/__tasqx/send', (route) =>
    route.request().postDataJSON().method === 'report.summary' ? route.fulfill({ status: 503, body: 'no' }) : route.continue(),
  );
  world.app.cli('start', '2');
  await expect(page.locator('.running-card')).toContainText('Ship the build');
});

test('a task the CLI adds behind the app arrives without a refresh', async ({ page }) => {
  await world.app.open(page);
  const grid = page.getByRole('grid', { name: 'Working set' });
  await expect(grid.getByRole('row').filter({ hasText: 'Write the brief' })).toBeVisible();
  world.app.cli('add', 'Added behind your back');
  await expect(grid.getByRole('row').filter({ hasText: 'Added behind your back' })).toBeVisible();
  await expect(card(page, 'Open')).toHaveAccessibleName('5 Open');
});

// Last, because it completes #1 for every test after it.
test('done per day counts what was finished today, and follows the CLI without a refresh', async ({ page }) => {
  await world.app.open(page);
  const chart = page.getByRole('region', { name: 'Done per day' }).getByRole('slider');
  await expect(chart).toHaveAccessibleName(/, 1 today$/);
  world.app.cli('done', '1');
  await expect(chart).toHaveAccessibleName(/, 2 today$/);
  await expect(page.getByRole('region', { name: 'Activity' }).getByRole('listitem').first()).toContainText('Done #1');
});
