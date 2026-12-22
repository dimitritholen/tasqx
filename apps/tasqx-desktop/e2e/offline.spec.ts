import type { Page } from '@playwright/test';

import { expect, inspector, scratchApp, test } from './harness';

/**
 * What each screen says and offers while the daemon is away (#127): the time
 * of its own copy, that it has none, no write, and what was typed. Its own
 * file because it stops this file's daemon.
 */

const world = scratchApp((seed) => {
  seed.cli('add', 'Read the snapshot');
  seed.cli('note', 'An idea to keep');
});

const notice = (page: Page) => page.getByRole('region', { name: 'Offline' });
const news = (page: Page) => page.getByTestId('connection-news');
const live = (page: Page) => expect(page.getByTestId('connection-status')).toHaveText('live', { timeout: 30_000 });
const today = (hour: number, minute: number) => new Date(2026, 8, 19, hour, minute);

async function visit(page: Page, name: string): Promise<void> {
  await page.getByRole('navigation').getByRole('link', { name: new RegExp(`^${name}`) }).first().click();
}

test('each screen says when its own copy was read, and one that has none says so', async ({ page }) => {
  // Only the clock on the wall is set; timers run as they do.
  await page.clock.setFixedTime(today(9, 0));
  await world.app.open(page, '#/tasks');
  await expect(page.getByRole('row').filter({ hasText: 'Read the snapshot' })).toBeVisible();
  await page.clock.setFixedTime(today(9, 10));
  await visit(page, 'Notes');
  await expect(page.getByRole('row').filter({ hasText: 'An idea to keep' })).toBeVisible();
  await page.clock.setFixedTime(today(9, 30));

  await world.app.stopDaemon();
  await expect(notice(page)).toContainText('Offline since 09:30.');
  await expect(notice(page)).toContainText('snapshot 09:10');
  await visit(page, 'Tasks');
  await expect(notice(page)).toContainText('snapshot 09:00');

  await visit(page, 'Reports');
  await expect(notice(page).getByRole('heading', { name: 'Can’t reach the daemon yet' })).toBeVisible();
  await expect(notice(page).getByRole('button', { name: 'Retry now' })).toBeEnabled();
  await expect(page.getByRole('main').getByRole('table')).toHaveCount(0);
  await notice(page).getByRole('link', { name: 'Connection settings' }).click();
  await expect(page.getByRole('main').getByRole('heading', { name: 'Connection' })).toBeVisible();

  await visit(page, 'Reports');
  await world.app.restartDaemon();
  await live(page);
  // The screen that was cold fills in by itself.
  await expect(page.getByRole('main').getByRole('table')).toBeVisible();
  await expect(notice(page)).toHaveCount(0);
});

test('a filter that is changed offline says that it applies later, and does once the daemon is back', async ({ page }) => {
  const later = page.getByRole('main').getByText(/^Applies once tasqx is back\./);
  const seeded = page.getByRole('row').filter({ hasText: 'Read the snapshot' });
  await world.app.open(page, '#/tasks');
  await expect(seeded).toBeVisible();
  await world.app.stopDaemon();
  await expect(notice(page)).toBeVisible();
  await expect(later).toHaveCount(0);

  await page.getByRole('textbox', { name: 'Filter' }).fill('+none');
  await page.keyboard.press('Enter');
  await expect(later).toBeVisible();
  await expect(seeded).toBeVisible();

  await world.app.restartDaemon();
  await live(page);
  await expect(later).toHaveCount(0);
  await expect(page.getByText('No task matches this filter')).toBeVisible();
});

test('offline offers no write, keeps what was typed, and saves it once the daemon is back', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=1');
  await page.keyboard.press('i');
  const edit = inspector(page).getByRole('button', { name: 'Edit', exact: true });
  await expect(edit).toBeEnabled();
  await page.getByRole('button', { name: 'New task' }).click();
  const form = page.getByRole('form', { name: 'New task' });
  await form.getByLabel('Title').fill('Typed before the outage');

  await world.app.stopDaemon();
  await expect(notice(page)).toBeVisible();
  await expect(form.getByRole('button', { name: 'Create' })).toBeDisabled();
  await expect(edit).toBeDisabled();
  await form.getByLabel('Title').press('Enter');
  await expect(form.getByLabel('Title')).toHaveValue('Typed before the outage');

  await world.app.restartDaemon();
  await live(page);
  expect(world.app.cli('list')).not.toContain('Typed before the outage');
  await expect(form.getByLabel('Title')).toHaveValue('Typed before the outage');
  await form.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('row').filter({ hasText: 'Typed before the outage' })).toBeVisible();
  expect(world.app.cli('list')).toContain('Typed before the outage');
});

test('a screen reader hears of an outage once, whatever the countdown and the tries do', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await live(page);
  await news(page).evaluate((line) => {
    const heard: string[] = [];
    Object.assign(window, { heard });
    new MutationObserver(() => heard.push(line.textContent ?? '')).observe(line, { childList: true, characterData: true, subtree: true });
  });
  const heard = () => page.evaluate(() => (window as unknown as { heard: string[] }).heard);

  await world.app.stopDaemon();
  const countdown = notice(page).getByText(/^Next try in \d+ s\.$/);
  await expect(notice(page)).toBeVisible();
  // It has ticked, and tried again, by the time it counts down from more than the first steps of the ladder.
  await expect(countdown).toHaveText(/Next try in [4-8] s\./, { timeout: 30_000 });
  await expect(countdown).toHaveText(/Next try in [1-2] s\./, { timeout: 30_000 });
  expect(await heard()).toEqual([expect.stringMatching(/^Offline since \d\d:\d\d\. Changes are paused\. Retrying automatically\.$/)]);

  await world.app.restartDaemon();
  await live(page);
  await expect(news(page)).toHaveText('Back online. Changes can be saved again.');
  expect(await heard()).toHaveLength(2);
});
