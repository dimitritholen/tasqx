import type { Page } from '@playwright/test';

import { expect, hold, test, scratchApp } from './harness';

/** Projects: the list, its counts, a project as a filter into Tasks, and what can be done with one (#106). */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha', '--desc', 'The first one');
  seed.cli('init', 'beta');
  seed.cli('init', 'gamma');
  seed.cli('archive', 'gamma');
  seed.cli('add', 'Alpha open', 'project:alpha');
  seed.cli('add', 'Alpha finished', 'project:alpha');
  seed.cli('done', '2');
  seed.cli('add', 'Beta open', 'project:beta');
});

test('every live project is listed with its description, counts and state', async ({ page }) => {
  await world.app.open(page, '#/projects');
  const alpha = page.getByRole('button', { name: /^alpha/ });
  await expect(alpha).toContainText('The first one');
  await expect(alpha).toContainText('1 open · 1 done');
  await expect(alpha).toContainText('default');
  await expect(page.getByRole('button', { name: /^beta/ })).toContainText('1 open · 0 done');
  // An archived one is counted, and listed with its pill once it is asked for.
  const gamma = page.getByRole('button', { name: /^gamma/ });
  await expect(gamma).toHaveCount(0);
  await page.getByRole('checkbox', { name: /^Show archived \(\d+\)$/ }).check();
  await expect(gamma.getByText('archived', { exact: true })).toBeVisible();
});

test('a project opens Tasks filtered to it', async ({ page }) => {
  await world.app.open(page, '#/projects');
  await page.getByRole('button', { name: /^beta/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await expect(page.getByLabel('Filter')).toHaveValue('project:beta');
  const grid = page.getByRole('grid', { name: 'Tasks' });
  await expect(grid.getByRole('row').filter({ hasText: 'Beta open' })).toBeVisible();
  await expect(grid.getByRole('row').filter({ hasText: 'Alpha open' })).toHaveCount(0);
});

test('a project the CLI creates appears without a refresh', async ({ page }) => {
  await world.app.open(page, '#/projects');
  await expect(page.getByRole('button', { name: /^alpha/ })).toBeVisible();
  world.app.cli('init', 'delta');
  await expect(page.getByRole('button', { name: /^delta/ })).toBeVisible();
});

interface Listed {
  name: string;
  description: string | null;
  default: boolean;
  archived: boolean;
}

const projects = () => world.app.json<{ projects: Listed[] }>('projects', '--all').projects;
const stored = (name: string) => projects().find((each) => each.name === name);
const row = (page: Page, name: string) => page.getByRole('button', { name: new RegExp(`^${name}(?![\\w.-])`) });
const press = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
const said = (page: Page) => page.locator('p[role="status"]');

test('a project is made with a name and a description, by keyboard', async ({ page }) => {
  await world.app.open(page, '#/projects');
  await press(page, 'New project').focus();
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Name')).toBeFocused();
  await page.keyboard.type('made.here');
  await page.keyboard.press('Tab');
  await page.keyboard.type('Made in the app');
  await page.keyboard.press('Enter');
  await expect(row(page, 'made.here')).toContainText('Made in the app');
  await expect(said(page)).toHaveText('made.here created, default stays alpha.');
  await expect(press(page, 'New project')).toBeFocused();
  expect(stored('made.here')).toMatchObject({ description: 'Made in the app', default: false, archived: false });
});

test('a name that is taken, also by an archived project, or that is empty gets the reason of the engine at the field', async ({ page }) => {
  await world.app.open(page, '#/projects');
  await press(page, 'New project').click();
  const name = page.getByLabel('Name');
  for (const [typed, reason] of [['gamma', 'project already exists: gamma'], ['', 'missing or empty required field: name']] as const) {
    await name.fill(typed);
    await press(page, 'Create project').click();
    await expect(name).toHaveAccessibleDescription(reason);
    await expect(name).toBeFocused();
    await expect(name).toHaveValue(typed);
  }
});

test('the default moves to the project that is chosen, and the focus stays on its row', async ({ page }) => {
  world.app.cli('init', 'next-default');
  await world.app.open(page, '#/projects');
  await press(page, 'Set default to next-default').focus();
  await page.keyboard.press('Enter');
  await expect(row(page, 'next-default')).toContainText(/default$/);
  await expect(row(page, 'next-default')).toBeFocused();
  await expect(said(page)).toHaveText('next-default now the default, was alpha.');
  expect(stored('next-default')?.default).toBe(true);
  world.app.cli('use', 'alpha');
  await expect(press(page, 'Set default to next-default')).toBeVisible();
});

test('archiving says what it leaves behind, and unarchiving puts it back, by keyboard', async ({ page }) => {
  for (const name of ['shelf', 'shelf-next']) world.app.cli('init', name);
  world.app.cli('add', 'Left on the shelf', 'project:shelf');
  world.app.cli('add', 'Late on the shelf', 'project:shelf', 'due:2020-01-01');
  await world.app.open(page, '#/projects');
  await expect(row(page, 'shelf')).toContainText('2 open');
  await press(page, 'Archive shelf').focus();
  await page.keyboard.press('Enter');
  const question = page.getByRole('group', { name: 'Archive shelf', exact: true });
  await expect(question).toContainText('2 open tasks left in it, 1 overdue.');
  await expect(question.getByRole('button', { name: 'Keep' })).toBeFocused();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(said(page)).toHaveText('shelf archived. 2 open tasks left in it, 1 overdue. Default unchanged.');
  await expect(row(page, 'shelf')).toHaveCount(0);
  await expect(row(page, 'shelf-next')).toBeFocused();
  expect(stored('shelf')?.archived).toBe(true);

  await page.getByRole('checkbox', { name: /^Show archived/ }).check();
  await press(page, 'Unarchive shelf').focus();
  await page.keyboard.press('Enter');
  await expect(said(page)).toHaveText('shelf unarchived. Its 2 open tasks count again in the working list, as their dates allow.');
  await expect(press(page, 'Archive shelf')).toBeVisible();
  await expect(row(page, 'shelf')).toBeFocused();
  expect(stored('shelf')?.archived).toBe(false);
});

test('a question about a project that another window archives goes away and says so', async ({ page }) => {
  world.app.cli('init', 'elsewhere');
  await world.app.open(page, '#/projects');
  await press(page, 'Archive elsewhere').click();
  world.app.cli('archive', 'elsewhere');
  await expect(said(page)).toHaveText('elsewhere is archived already; it was not archived from here.');
  await expect(page.getByRole('group', { name: 'Archive elsewhere' })).toHaveCount(0);
});

test('a name typed while the project before it is being made is kept, also over another screen', async ({ page }) => {
  await world.app.open(page, '#/projects');
  const create = await hold(page, 'project.create');
  await press(page, 'New project').click();
  await page.getByLabel('Name').fill('slow.one');
  await page.keyboard.press('Enter');
  await expect.poll(() => create.count).toBe(1);
  await page.getByLabel('Name').fill('typed.since');
  await page.evaluate(() => void (window.location.hash = '#/tasks'));
  await expect(page.getByRole('grid', { name: 'Tasks' })).toBeVisible();
  create.release();
  await expect.poll(() => stored('slow.one')).toBeDefined();
  await page.evaluate(() => void (window.location.hash = '#/projects'));
  await expect(row(page, 'slow.one')).toBeVisible();
  await expect(page.getByLabel('Name')).toHaveValue('typed.since');
});

for (const length of [48, 90]) {
  test(`a name of ${length} characters without a break leaves room for the rest of its row at 800 x 600`, async ({ page }) => {
    const name = 'customerretentionresearchfollowuprecommendations'.repeat(2).slice(0, length);
    world.app.cli('init', name, '--desc', 'What we learned from the customers who left');
    await page.setViewportSize({ width: 800, height: 600 });
    await world.app.open(page, '#/projects');
    const item = page.locator('.project-item').filter({ has: page.getByText(name, { exact: true }) });
    await expect(item).toContainText('0 open');
    await expect(item.getByText(name, { exact: true })).toHaveAttribute('title', name);
    const parts = ['.project-name', '.project-description', '.project-counts', '.project-acts'];
    const boxes = await Promise.all(parts.map(async (part) => ({ part, ...(await item.locator(part).boundingBox())! })));
    const frame = (await page.locator('.project-list').boundingBox())!;
    for (const [at, box] of boxes.entries()) {
      expect(box.width, box.part).toBeGreaterThan(60);
      expect(box.x + box.width, box.part).toBeLessThanOrEqual(frame.x + frame.width + 1);
      for (const other of boxes.slice(at + 1)) {
        const apart = box.x + box.width <= other.x + 1 || other.x + other.width <= box.x + 1 || box.y + box.height <= other.y + 1 || other.y + other.height <= box.y + 1;
        expect(apart, `${box.part} and ${other.part} overlap`).toBe(true);
      }
    }
    // On two lines, and the name on the first.
    expect(boxes[1]!.y).toBeGreaterThanOrEqual(boxes[0]!.y + boxes[0]!.height - 1);
  });
}

test('a line that says a long name without a break stays in the screen', async ({ page }) => {
  const name = 'followuprecommendations'.repeat(4).slice(0, 90);
  world.app.cli('init', name);
  await page.setViewportSize({ width: 800, height: 600 });
  await world.app.open(page, '#/projects');
  const cut = (selector: string) => page.locator(selector).evaluate((el) => el.scrollWidth - el.clientWidth);
  await press(page, `Set default to ${name}`).click();
  await expect(said(page)).toContainText('now the default');
  expect(await cut('.project-said')).toBeLessThanOrEqual(0);
  await press(page, 'New project').click();
  await page.getByLabel('Name').fill(name);
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Name')).toHaveAccessibleDescription(`project already exists: ${name}`);
  expect(await cut('form.new-task')).toBeLessThanOrEqual(0);
  world.app.cli('use', 'alpha');
});

test('the counts end at the right in a narrow window, with a description or without', async ({ page }) => {
  world.app.cli('init', 'bare');
  world.app.cli('init', 'told', '--desc', 'Short');
  await page.setViewportSize({ width: 800, height: 600 });
  await world.app.open(page, '#/projects');
  const end = async (name: string) => {
    const box = (await row(page, name).locator('.project-counts').boundingBox())!;
    return Math.round(box.x + box.width);
  };
  expect(await end('bare')).toBe(await end('told'));
});

test('Keep takes back a yes whose counts are still being read', async ({ page }) => {
  world.app.cli('init', 'kept.back');
  await world.app.open(page, '#/projects');
  await press(page, 'Archive kept.back').click();
  const question = page.getByRole('group', { name: 'Archive kept.back', exact: true });
  await expect(question.getByRole('button', { name: 'Archive' })).toBeEnabled();
  const counts = await hold(page, 'report.summary');
  await question.getByRole('button', { name: 'Archive' }).click();
  await expect.poll(() => counts.count).toBeGreaterThan(0);
  await question.getByRole('button', { name: 'Keep' }).click();
  counts.release();
  // The next one goes through, and nothing went out before it.
  await press(page, 'Set default to kept.back').click();
  await expect(said(page)).toContainText('kept.back now the default');
  expect(stored('kept.back')?.archived).toBe(false);
  world.app.cli('use', 'alpha');
});
