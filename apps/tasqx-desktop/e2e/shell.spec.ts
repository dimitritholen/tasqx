import { expect, test, scratchApp } from './harness';

/** The shell: every screen is reachable, the palette and the keys drive it. */

const world = scratchApp((seed) => {
  seed.cli('add', 'Shell seed task');
});

const SCREENS = [
  { nav: 'Dashboard', heading: 'Dashboard', hash: '#/dashboard' },
  { nav: 'Tasks', heading: 'Tasks', hash: '#/tasks' },
  { nav: 'Projects', heading: 'Projects', hash: '#/projects' },
  { nav: 'Memory', heading: 'Memory', hash: '#/memory' },
  { nav: 'Notes', heading: 'Notes', hash: '#/notes' },
  { nav: 'Graph', heading: 'Graph', hash: '#/graph' },
  { nav: 'Charts', heading: 'Charts', hash: '#/charts' },
  { nav: 'Reports', heading: 'Reports', hash: '#/reports' },
  { nav: 'Settings', heading: 'Settings', hash: '#/settings' },
];

test('the sidebar reaches every screen, and marks the one it is on', async ({ page }) => {
  await world.app.open(page);
  const nav = page.getByRole('navigation', { name: 'Screens' });
  for (const screen of SCREENS) {
    await nav.getByRole('link', { name: screen.nav }).click();
    await expect(page).toHaveURL(new RegExp(`${screen.hash.replace('/', '\\/')}$`));
    await expect(page.getByRole('heading', { level: 1, name: screen.heading })).toBeVisible();
    await expect(nav.getByRole('link', { name: screen.nav })).toHaveAttribute('aria-current', 'page');
  }
});

test('the command palette finds a screen by name and goes there', async ({ page }) => {
  await world.app.open(page);
  await page.getByRole('button', { name: 'Command palette' }).click();
  const palette = page.getByRole('dialog', { name: 'Command palette' });
  await palette.getByRole('combobox', { name: 'Command' }).fill('notes');
  await palette.getByRole('combobox', { name: 'Command' }).press('Enter');
  await expect(palette).toBeHidden();
  await expect(page.getByRole('heading', { level: 1, name: 'Notes' })).toBeVisible();
});

test('the go-to keys switch screens', async ({ page }) => {
  await world.app.open(page);
  await page.keyboard.press('g');
  await page.keyboard.press('t');
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await page.keyboard.press('g');
  await page.keyboard.press('m');
  await expect(page.getByRole('heading', { level: 1, name: 'Memory' })).toBeVisible();
  await page.keyboard.press('g');
  await page.keyboard.press('d');
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
});

test('the inspector toggles from the toolbar', async ({ page }) => {
  await world.app.open(page);
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
  await page.getByRole('button', { name: 'Hide inspector' }).click();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
  await page.getByRole('button', { name: 'Show inspector' }).click();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
});

test('an unknown route lands on the dashboard', async ({ page }) => {
  await world.app.open(page, '#/no-such-screen');
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
});
