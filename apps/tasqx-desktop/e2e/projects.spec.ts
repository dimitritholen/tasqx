import { expect, test, scratchApp } from './harness';

/** Projects: the list, its counts, and a project as a filter into Tasks. */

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
  // An archived project is not listed at all: project.list is asked without
  // archived ones, so the screen's `archived` pill never renders (gap #GAP_PROJECTS).
  await expect(page.getByRole('button', { name: /^gamma/ })).toHaveCount(0);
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
