import type { Locator, Page } from '@playwright/test';

import { expect, test, scratchApp } from './harness';

/** What a full dashboard shows before anything is scrolled (D328). */

const QUOTED = 'the "big" move';
const LONG = 'Renew the certificate of the public site before the old one runs out on every host';

const world = scratchApp((seed) => {
  for (const name of ['alpha', 'beta', 'gamma', 'delta', 'epsilon', QUOTED]) seed.cli('init', name);
  for (const name of ['beta', 'gamma', 'delta', 'epsilon']) seed.cli('add', `Work on ${name}`, `project:${name}`); // #1–4
  seed.cli('add', LONG, 'due:yesterday', 'project:alpha'); // #5
  seed.cli('add', 'Waits for the certificate', 'project:alpha'); // #6
  seed.cli('dep', '6', '5');
  seed.cli('add', 'Pack the boxes', '--project', QUOTED); // #7
  for (let id = 8; id < 14; id += 1) {
    seed.cliAt(id - 7, 'add', `Finished ${id}`, 'project:alpha');
    seed.cliAt(id - 7, 'done', String(id));
  }
});

/** The lowest pixel the screen shows: the key strip is below it. */
const floor = async (page: Page) => {
  const box = (await page.locator('#main-content').boundingBox())!;
  return box.y + box.height;
};
const bottom = async (one: Locator) => {
  const box = (await one.boundingBox())!;
  return box.y + box.height;
};

async function dashboard(page: Page, width: number, height: number): Promise<void> {
  await page.setViewportSize({ width, height });
  await world.app.open(page);
  await expect(page.getByRole('region', { name: 'Done per day' }).getByRole('slider')).toBeAttached();
}

test('at the 640x480 floor two tasks of the queue are in sight under the tiles', async ({ page }) => {
  await dashboard(page, 640, 480);
  const second = page.getByRole('grid', { name: 'Working set' }).locator('[aria-rowindex="3"]');
  expect(await bottom(second)).toBeLessThanOrEqual(await floor(page));
});

test('at 1024x700 the two rows of tiles are as low as in the design, so the queue starts high', async ({ page }) => {
  await dashboard(page, 1024, 700);
  for (const tile of await page.locator('.card-row .card').all()) expect((await tile.boundingBox())!.height).toBeLessThanOrEqual(100);
});

test('at 1280x800 the activity starts in sight', async ({ page }) => {
  await dashboard(page, 1280, 800);
  const first = page.getByRole('region', { name: 'Activity' }).getByRole('listitem').first();
  expect(await bottom(first)).toBeLessThanOrEqual(await floor(page));
});

test('a long title in a tile gets two lines before it is cut', async ({ page }) => {
  for (const [width, height] of [[1280, 800], [1024, 700], [640, 480]] as const) {
    await dashboard(page, width, height);
    const lead = page.getByRole('button', { name: '1 Overdue' }).getByText(LONG);
    const lines = await lead.evaluate((el) => el.clientHeight / Number.parseFloat(getComputedStyle(el).lineHeight));
    expect(Math.round(lines), `${width}x${height}`).toBe(2);
  }
});

test('the late and blocked marks stand beside the count, in the size of the text', async ({ page }) => {
  await dashboard(page, 1280, 800);
  const bar = page.getByRole('region', { name: 'Projects' }).getByRole('link', { name: /^alpha/ });
  const [open, hold, late] = await Promise.all(['b', '.load-hold', '.load-late'].map(async (part) => (await bar.locator(part).boundingBox())!));
  expect(hold!.x - (open!.x + open!.width)).toBeLessThanOrEqual(12);
  expect(late!.x - (hold!.x + hold!.width)).toBeLessThanOrEqual(12);
  const size = (one: Locator) => one.evaluate((el) => Number.parseFloat(getComputedStyle(el).fontSize));
  expect(await size(bar.locator('.load-late'))).toBeGreaterThanOrEqual(await size(bar.locator('.load-name')));
});

test('at the 640x480 floor the words of a figure on Charts stand in line under it', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, '#/charts');
  const tile = page.locator('.figure-tile').first();
  await expect(tile).toBeVisible();
  const starts = await tile.locator('> :not(.spark)').evaluateAll((all) => all.map((el) => el.getBoundingClientRect().x + Number.parseFloat(getComputedStyle(el).paddingLeft)));
  expect(new Set(starts).size, String(starts)).toBe(1);
});

test('a project with quotes in its name opens its own tasks', async ({ page }) => {
  await world.app.open(page, '#/projects');
  await page.getByRole('button', { name: new RegExp(`^${QUOTED}`) }).click();
  await expect(page.getByRole('row').filter({ hasText: 'Pack the boxes' })).toBeVisible();
});
