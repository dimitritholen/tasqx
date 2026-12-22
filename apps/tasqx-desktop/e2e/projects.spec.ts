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
