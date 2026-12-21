import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

/** Charts: each of the four, through the data table every figure carries. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('init', 'beta');
  seed.cli('add', 'Lay the base', 'project:alpha', 'est:2h'); // #1
  seed.cli('add', 'Build on it', 'project:alpha', '+ui'); // #2
  seed.cli('dep', '2', '1');
  // #3's life spread over three days, so the flow has history to draw.
  seed.cliAt(3, 'add', 'Beta work', 'project:beta');
  seed.cliAt(2, 'start', '3');
  seed.cliAt(1, 'done', '3');
});

async function chart(page: Page, label: RegExp): Promise<void> {
  await page.getByRole('group', { name: 'Chart' }).getByRole('button', { name: label }).click();
  await expect(page.getByRole('group', { name: 'Chart' }).getByRole('button', { name: label })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
}

async function dataTable(page: Page, name: string) {
  await page.getByText('Data table').click();
  return page.getByRole('table', { name });
}

test('the DAG draws the dependency and lists it', async ({ page }) => {
  await world.app.open(page, '#/charts');
  await chart(page, /^Dependencies/);
  const table = await dataTable(page, 'Dependencies');
  await expect(table.getByRole('row').filter({ hasText: '#1 Lay the base' })).toContainText('#2 Build on it');
});

test('a DAG node opens its task in the inspector', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=dag');
  await page.getByRole('button', { name: /^#2 Build on it,/ }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Build on it' })).toBeVisible();
});

test('the treemap groups tasks by project and tag', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap');
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Build on it' })).toContainText('alpha');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toHaveCount(0);
});

test('Include done adds closed tasks to the treemap', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap');
  // Controlled by the route: the box ticks once the hash has changed.
  await page.getByLabel('Include done').click();
  await expect(page).toHaveURL(/done=1/);
  await expect(page.getByLabel('Include done')).toBeChecked();
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toBeVisible();
});

test('the project filter scopes a chart', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap&done=1');
  await page.getByRole('combobox', { name: 'Project' }).selectOption('beta');
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toBeVisible();
  await expect(table.getByRole('row').filter({ hasText: 'Lay the base' })).toHaveCount(0);
});

test('the flow replays each day from the events', async ({ page }) => {
  await world.app.open(page, '#/charts');
  const chart = page.getByRole('slider', { name: /^Burn-up/ });
  await expect(chart).toHaveAccessibleName(/to today: 1 done, 2 open$/);
  await chart.focus();
  // #3 was added three days ago, started a day later and done yesterday.
  const said = [/today, scope 3, done 1, active 0, waiting 2$/, /scope 1, done 1, active 0, waiting 0$/, /scope 1, done 0, active 1, waiting 0$/, /scope 1, done 0, active 0, waiting 1$/, /scope 0,/];
  for (const words of said) {
    await expect(chart).toHaveAttribute('aria-valuetext', words);
    await page.keyboard.press('ArrowLeft');
  }
});

test('the Sky lists every task in its data table', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=sky');
  await expect(page.getByText(/^Sky: 2 tasks around \d+ project stars$/).first()).toBeVisible();
  const table = await dataTable(page, 'Tasks');
  await expect(table.getByRole('button', { name: '#1 Lay the base' })).toBeVisible();
  await expect(table.getByRole('button', { name: '#2 Build on it' })).toBeVisible();
});

// Last on purpose: it finishes a task in the store every test here shares.
test('the flow follows a task the CLI finishes, without a refresh', async ({ page }) => {
  await world.app.open(page, '#/charts');
  const chart = page.getByRole('slider', { name: /^Burn-up/ });
  await expect(chart).toHaveAccessibleName(/1 done, 2 open$/);
  world.app.cli('done', '1');
  await expect(chart).toHaveAccessibleName(/2 done, 1 open$/);
  await expect(page.getByRole('slider', { name: /^Done per day over 26 weeks, 2 in all$/ })).toBeVisible();
});
