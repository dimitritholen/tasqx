import { expect, test, scratchApp } from './harness';

/** Settings: the theme, the update switch, and the connection panel. */

const world = scratchApp((seed) => {
  seed.cli('add', 'Settings seed task');
});

test('the theme applies at once and survives a reload', async ({ page }) => {
  await world.app.open(page, '#/settings');
  await page.getByLabel('Theme').selectOption('light');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.getByLabel('Theme').selectOption('dark');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.reload();
  await expect(page.getByTestId('connection-status')).toHaveText('live');
  await expect(page.getByLabel('Theme')).toHaveValue('dark');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('the update check is off until switched on, and remembered', async ({ page }) => {
  await world.app.open(page, '#/settings');
  const check = page.getByLabel('Check for a newer release');
  await expect(check).not.toBeChecked();
  await check.check();
  await page.reload();
  await expect(page.getByLabel('Check for a newer release')).toBeChecked();
});

test('the connection panel is live and Ping answers with the API', async ({ page }) => {
  await world.app.open(page, '#/settings');
  await expect(page.getByTestId('connection-panel-status')).toHaveText('live');
  await expect(page.getByText('dev-bridge', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Ping' }).click();
  await expect(page.getByRole('status').filter({ hasText: /^api \d+, \d+ methods$/ })).toBeVisible();
});

test('Stop disconnects and Connect comes back live', async ({ page }) => {
  await world.app.open(page, '#/settings');
  const panel = page.getByRole('region', { name: 'Connection' });
  await panel.getByRole('button', { name: 'Stop' }).click();
  await expect(page.getByTestId('connection-status')).toHaveText('disconnected');
  await expect(panel.getByRole('button', { name: 'Ping' })).toBeDisabled();
  await panel.getByRole('button', { name: 'Connect' }).click();
  await expect(page.getByTestId('connection-status')).toHaveText('live');
});
