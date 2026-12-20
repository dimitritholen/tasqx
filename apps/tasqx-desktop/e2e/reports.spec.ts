import { expect, test, scratchApp } from './harness';

/** Reports: report.summary grouped three ways, over a period. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('init', 'beta');
  seed.cli('add', 'Alpha one', 'project:alpha', '!H', 'est:1h');
  seed.cli('add', 'Alpha two', 'project:alpha');
  seed.cli('add', 'Beta one', 'project:beta', '!H');
  seed.cli('done', '3');
});

function report(page: import('@playwright/test').Page) {
  return page.getByRole('table', { name: 'Report' });
}

test('by project, each project with its count and the total', async ({ page }) => {
  await world.app.open(page, '#/reports');
  await expect(report(page).getByRole('row', { name: /^alpha/ })).toContainText('2');
  await expect(report(page).getByRole('row', { name: /^beta/ })).toContainText('1');
  await expect(report(page).getByRole('row', { name: /^Total/ })).toContainText('3');
});

test('by status and by priority', async ({ page }) => {
  await world.app.open(page, '#/reports');
  await page.getByLabel('Group by').selectOption('status');
  await expect(report(page).getByRole('row', { name: /^pending/ })).toContainText('2');
  await expect(report(page).getByRole('row', { name: /^done/ })).toContainText('1');
  await page.getByLabel('Group by').selectOption('priority');
  await expect(report(page).getByRole('row', { name: /^H/ })).toContainText('2');
});

test('a period keeps the report and its total', async ({ page }) => {
  await world.app.open(page, '#/reports');
  await page.getByLabel('Period').selectOption({ label: 'Last 7 days' });
  await expect(report(page).getByRole('row', { name: /^Total/ })).toBeVisible();
});
