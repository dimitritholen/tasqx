import { cutAtTheFloor } from './cutAtTheFloor';
import { expect, test, scratchApp } from './harness';

/** The shell: every screen is reachable, the palette and the keys drive it. */

const world = scratchApp((seed) => {
  seed.cli('add', 'Shell seed task');
  seed.cli('start', '1');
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
    // A link's name carries its count where it has one: "Tasks, 1 open" (D307).
    const link = nav.getByRole('link', { name: new RegExp(`^${screen.nav}(, .+)?$`) });
    await link.click();
    await expect(page).toHaveURL(new RegExp(`${screen.hash.replace('/', '\\/')}$`));
    await expect(page.getByRole('heading', { level: 1, name: screen.heading })).toBeVisible();
    await expect(link).toHaveAttribute('aria-current', 'page');
  }
});

test('the command palette finds a screen by name and goes there', async ({ page }) => {
  await world.app.open(page);
  await page.getByRole('button', { name: 'Search' }).click();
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

test('the pane starts closed and toggles from the toolbar (D307)', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=1');
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
  await page.getByRole('button', { name: 'Show inspector' }).click();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
  await page.getByRole('button', { name: 'Hide inspector' }).click();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
});

test('an unknown route lands on the dashboard', async ({ page }) => {
  await world.app.open(page, '#/no-such-screen');
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
});

test('at the 640x480 floor every rail icon and shown key is whole, also with a task running', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  for (const screen of SCREENS) {
    await world.app.open(page, screen.hash);
    await expect(page.getByRole('region', { name: 'Running, 1' })).toBeVisible();
    expect(await page.evaluate(cutAtTheFloor), screen.nav).toEqual({ cut: [], scrolls: 0 });
  }
});

test('a rail beside an open pane is whole on a low window too, where the running clock shows', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 480 });
  await world.app.open(page, '#/tasks?sel=1');
  await page.getByRole('button', { name: 'Show inspector' }).click();
  await expect(page.locator('.app-shell')).toHaveAttribute('data-rail', 'true');
  await expect(page.getByRole('region', { name: 'Running, 1' })).toBeVisible();
  expect(await page.evaluate(cutAtTheFloor)).toEqual({ cut: [], scrolls: 0 });
});
