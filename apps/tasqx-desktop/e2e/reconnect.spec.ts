import { expect, test, scratchApp } from './harness';

/**
 * The daemon going away and coming back: the offline banner, its retry, and
 * the data that was written while the app was cut off. Its own file because
 * it stops this file's daemon.
 */

const world = scratchApp((seed) => {
  seed.cli('add', 'Before the outage');
});

test('a daemon restart shows the offline banner, and Retry now reconnects with what changed meanwhile', async ({
  page,
}) => {
  await world.app.open(page, '#/tasks');
  const grid = page.getByRole('grid', { name: 'Tasks' });
  await expect(grid.getByRole('row').filter({ hasText: 'Before the outage' })).toBeVisible();

  await world.app.stopDaemon();
  const banner = page.getByRole('alert').filter({ hasText: 'Offline' });
  await expect(banner).toBeVisible();
  await expect(page.getByTestId('connection-status')).not.toHaveText('live');

  // Written while the app could not see the store.
  world.app.cli('add', 'During the outage');
  await world.app.restartDaemon();
  await banner.getByRole('button', { name: 'Retry now' }).click();

  await expect(page.getByTestId('connection-status')).toHaveText('live');
  await expect(banner).toBeHidden();
  await expect(grid.getByRole('row').filter({ hasText: 'During the outage' })).toBeVisible();
});

test('the palette Reconnect command reconnects a live app', async ({ page }) => {
  await world.app.open(page, '#/dashboard');
  await page.getByRole('button', { name: 'Command palette' }).click();
  const box = page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox', { name: 'Command' });
  await box.fill('Reconnect');
  await box.press('Enter');
  await expect(page.getByTestId('connection-status')).toHaveText('live');
  await expect(page.getByRole('grid', { name: 'Working set' }).getByRole('row').filter({ hasText: 'Before the outage' })).toBeVisible();
});
