import { expect, test, scratchApp } from './harness';

/**
 * The daemon going away and coming back: the offline banner, its retry, and
 * the data that was written while the app was cut off. Its own file because
 * it stops this file's daemon.
 */

const world = scratchApp((seed) => {
  seed.cli('add', 'Before the outage');
});

test('a daemon outage shows the offline banner, and the app comes back by itself with what changed meanwhile', async ({
  page,
}) => {
  await world.app.open(page, '#/tasks');
  const grid = page.getByRole('grid', { name: 'Tasks' });
  await expect(grid.getByRole('row').filter({ hasText: 'Before the outage' })).toBeVisible();

  await world.app.stopDaemon();
  // The list had loaded, so this is the warm notice over the last copy (D307).
  await expect(page.getByRole('region', { name: 'Offline' })).toBeVisible();
  await expect(page.getByTestId('key-strip')).toContainText('READ-ONLY');
  await expect(page.getByTestId('connection-status')).not.toHaveText('live');

  // Written while the app could not see the store.
  world.app.cli('add', 'During the outage');
  await world.app.restartDaemon();

  // The retry ladder reconnects on its own; no click is needed.
  await expect(page.getByTestId('connection-status')).toHaveText('live', {
    timeout: 30_000,
  });
  await expect(page.getByRole('region', { name: 'Offline' })).toBeHidden();
  await expect(grid.getByRole('row').filter({ hasText: 'During the outage' })).toBeVisible();
});

test('Stop ends the retries, and Try again reconnects once the daemon is back', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await expect(page.getByRole('grid', { name: 'Tasks' }).getByRole('row').filter({ hasText: 'Before the outage' })).toBeVisible();
  await world.app.stopDaemon();
  const banner = page.getByRole('region', { name: 'Offline' });
  // Stop first: with the retry ladder running, the app could reconnect on its
  // own before Retry now is clicked, and the test would prove nothing.
  await banner.getByRole('button', { name: 'Stop' }).click();
  await expect(banner).toContainText('Offline, not retrying.');

  world.app.cli('add', 'Written while stopped');
  await world.app.restartDaemon();
  await expect(page.getByTestId('connection-status')).not.toHaveText('live');
  await banner.getByRole('button', { name: 'Try again' }).click();

  await expect(page.getByTestId('connection-status')).toHaveText('live');
  await expect(banner).toBeHidden();
  await expect(
    page.getByRole('grid', { name: 'Tasks' }).getByRole('row').filter({ hasText: 'Written while stopped' }),
  ).toBeVisible();
});

test('the palette Reconnect command opens a new connection, and the app is live on it', async ({ page }) => {
  await world.app.open(page, '#/dashboard');
  // Armed first: a Reconnect that did nothing would leave the old stream up
  // and the app just as live, so the new stream is what proves it ran.
  const reopened = page.waitForRequest((request) => request.url().includes('/__tasqx/events'));
  await page.getByRole('button', { name: 'Search' }).click();
  const box = page.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox', { name: 'Command' });
  await box.fill('Reconnect');
  await box.press('Enter');
  await reopened;
  await expect(page.getByTestId('connection-status')).toHaveText('live');

  // And the new stream carries events: a write from outside shows up on its own.
  world.app.cli('add', 'After the palette reconnect');
  await expect(
    page.getByRole('grid', { name: 'Working set' }).getByRole('row').filter({ hasText: 'After the palette reconnect' }),
  ).toBeVisible();
});
