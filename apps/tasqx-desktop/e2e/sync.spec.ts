import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Page } from '@playwright/test';

import { expect, inspector, scratchApp, test, type ScratchApp } from './harness';
import { removeScratch, scratchFolder } from '../src/test/scratchFolder';

/**
 * Settings › Sync over real daemons (D379, D380): two scratch stores that share
 * a scratch folder through `tasqx-remote-dir`, as two computers do.
 */

let shared = '';
/** Another one, of one store alone. */
let quiet = '';
// Not while the file loads: the runner loads it too, and runs no `afterAll`.
test.beforeAll(() => {
  shared = scratchFolder();
  quiet = scratchFolder();
});
/** Whoever pushes waits for this file to go, 30 seconds long. */
const lock = () => join(shared, 'lock');

const a = scratchApp((seed) => {
  seed.cli('add', 'From a');
  seed.syncThrough(shared);
});
const b = scratchApp((seed) => {
  seed.cli('add', 'From b');
  seed.syncThrough(shared);
});
const alone = scratchApp();
/** The passphrase of that one. */
const key = () => `${alone.app.daemon.db}.sync.key`;

test.afterAll(() => [shared, quiet].forEach(removeScratch));

const panel = (page: Page) => page.getByRole('region', { name: 'Sync' });
const line = (page: Page) => panel(page).getByRole('status');

/** Press Sync now, and see it end in `words`. */
async function sync(page: Page, app: ScratchApp, words: RegExp): Promise<void> {
  await app.open(page, '#/settings');
  await panel(page).getByRole('button', { name: 'Sync now' }).click();
  await expect(line(page)).toHaveText(words, { timeout: 30_000 });
}

const titles = (app: ScratchApp): string[] => app.json<{ tasks: { title: string }[] }>('export').tasks.map(({ title }) => title).sort();

test('two stores end with all tasks, and a changed number is named', async ({ page }) => {
  await sync(page, a.app, /^Synced just now\. No tasks came in\. This computer sent its tasks\.$/);
  await sync(page, b.app, /^Synced just now\. 1 new task came in\. This computer sent its tasks\.$/);
  await expect(panel(page).getByRole('listitem')).toHaveText(/^#1 is now #2 From a$|^#1 is now #2 From b$/);
  await sync(page, a.app, /1 new task/);
  expect(titles(a.app)).toEqual(['From a', 'From b']);
  expect(titles(b.app)).toEqual(['From a', 'From b']);
});

test('what comes in shows on an open list and leaves what somebody types', async ({ page, context }) => {
  a.app.cli('add', 'Later at a');
  await sync(page, a.app, /This computer sent its tasks/);
  await b.app.open(page, '#/tasks?sel=1');
  await page.keyboard.press('i');
  const box = inspector(page).getByLabel('Add an annotation');
  await box.fill('half a thought');
  const other = await context.newPage();
  await sync(other, b.app, /new tasks? came in/);
  await expect(page.getByRole('row', { name: /Later at a/ })).toBeVisible();
  await expect(box).toHaveValue('half a thought');
});

test('a running sync shows after leaving Settings, holds up nothing, and moves nothing', async ({ page }) => {
  a.app.cli('add', 'While it runs');
  await a.app.open(page, '#/settings');
  const box = panel(page).getByRole('checkbox', { name: 'Sync automatically' });
  await expect(box).toBeVisible();
  const now = panel(page).getByRole('button', { name: 'Sync now' });
  // A click scrolls to a button that is not all in view, so that comes first.
  await now.hover();
  const before = await box.boundingBox();
  const size = await now.boundingBox();
  writeFileSync(lock(), '');
  await now.dblclick();
  await expect(line(page)).toHaveText('Syncing. You can go on working.');
  await expect(now).toBeFocused();
  // It looks like any button that is off, and keeps its place.
  await expect(now).toHaveCSS('border-style', 'dashed');
  expect(await now.boundingBox()).toEqual(size);
  expect(await box.boundingBox()).toEqual(before);

  await page.getByRole('link', { name: /^Tasks/ }).first().click();
  await expect(page.getByRole('row', { name: /While it runs/ })).toBeVisible();
  await page.goBack();
  await expect(line(page)).toHaveText('Syncing. You can go on working.');
  rmSync(lock());
  await expect(line(page)).toHaveText(/This computer sent its tasks/, { timeout: 30_000 });
  // Coming back began at the top of the page again.
  await now.hover();
  expect(await box.boundingBox()).toEqual(before);
});

test('a sync in a terminal is seen to run and to end', async ({ page }) => {
  await b.app.open(page, '#/settings');
  b.app.cli('add', 'By hand');
  writeFileSync(lock(), '');
  const byHand = b.app.daemon.spawn(['sync']);
  await expect(line(page)).toHaveText('A sync is running in another program, such as a terminal.', { timeout: 20_000 });
  rmSync(lock());
  await byHand;
  await expect(line(page)).toHaveText('No sync is running.');
});

test('the switch is the setting of the file, whoever changes it', async ({ page }) => {
  const config = join(a.app.daemon.scratch, 'config.toml');
  writeFileSync(config, '# mine\n[sync]\nautomatic = false # not yet\n');
  await a.app.open(page, '#/settings');
  const box = panel(page).getByRole('checkbox', { name: 'Sync automatically' });
  await expect(box).not.toBeChecked();
  // The words are the box, too, and they stand beside it.
  const words = panel(page).getByText('Sync automatically', { exact: true });
  const [at, beside] = [await box.boundingBox(), await words.boundingBox()];
  expect(beside!.x).toBeGreaterThan(at!.x + at!.width);
  expect(Math.abs(beside!.y + beside!.height / 2 - at!.y - at!.height / 2)).toBeLessThan(2);
  await words.click();
  await expect(box).toBeChecked();
  expect(readFileSync(config, 'utf8')).toBe('# mine\n[sync]\nautomatic = true # not yet\n');
  a.app.cli('config', 'set', 'sync.automatic', 'false');
  await expect(box).not.toBeChecked({ timeout: 15_000 });
});

test('a store that is not set up says how, and shows it once it is', async ({ page }) => {
  await alone.app.open(page, '#/settings');
  await expect(panel(page).getByText('tasqx sync setup')).toBeVisible();
  await expect(panel(page).getByRole('checkbox')).toHaveCount(0);
  alone.app.syncThrough(quiet);
  await expect(panel(page).getByText(quiet)).toBeVisible({ timeout: 15_000 });
  const now = panel(page).getByRole('button', { name: 'Sync now' });
  await now.click();
  await expect(line(page)).toHaveText(/^Synced just now\. No tasks came in\. This computer/, { timeout: 30_000 });
  await now.click();
  await expect(line(page)).toHaveText('Synced just now. Nothing new: no tasks came in, and there was nothing to send.', { timeout: 30_000 });
});

test('a sync that needs a person says so on every screen and leads to what to do', async ({ page }) => {
  renameSync(key(), `${key()}.away`);
  await page.setViewportSize({ width: 640, height: 480 });
  await alone.app.open(page, '#/tasks');
  await page.getByRole('link', { name: 'See what to do' }).click();
  await expect(page.getByRole('heading', { name: 'Sync', exact: true })).toBeInViewport();
  const ring = await page.getByRole('heading', { name: 'Sync', exact: true }).boundingBox();
  expect(ring!.width).toBeLessThan(60);
  await expect(panel(page).getByRole('alert')).toContainText('tasqx sync setup');
  await expect(page.getByText('Sync has stopped and waits for you.')).toHaveCount(0);
  expect(existsSync(lock())).toBe(false);
});

test('what was wrong waits for nobody while a sync runs, and takes the same room', async ({ page }) => {
  renameSync(`${key()}.away`, key());
  alone.app.cli('add', 'By hand');
  await alone.app.open(page, '#/settings');
  const box = panel(page).getByRole('checkbox', { name: 'Sync automatically' });
  const hold = join(quiet, 'lock');
  writeFileSync(hold, '');
  const byHand = alone.app.daemon.spawn(['sync']);
  await expect(line(page)).toHaveText('A sync is running in another program, such as a terminal.', { timeout: 20_000 });
  // The one that runs has read it.
  renameSync(key(), `${key()}.away`);
  await expect(panel(page).getByText('The sync that runs now shows if it is solved.')).toBeVisible();
  await expect(panel(page).getByRole('alert')).toHaveCount(0);
  await box.hover();
  const during = await box.boundingBox();
  rmSync(hold);
  await byHand;
  await expect(panel(page).getByRole('alert')).toContainText('Then press Sync now.');
  expect(await box.boundingBox()).toEqual(during);
});
