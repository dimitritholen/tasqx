import type { Page } from '@playwright/test';

import { expect, hold, inspector, scratchApp, test } from './harness';

/** An open form of the triage inbox on a real daemon, in the smallest window: what it says is where the focus is (#110). */

const world = scratchApp((seed) => {
  for (let at = 1; at <= 5; at += 1) seed.cli('add', `Find these birds, number ${at}, and write down where they were seen`);
});

const propose = (title: string): string => String(world.app.json<{ short_id: number }>('add', title, '--triage').short_id);
const status = (id: string): string => world.app.json<{ status: string }>('show', id).status;
const LONG = 'A proposal with a title that is long enough to take more than one line of the task pane in a small window';

async function openIt(page: Page): Promise<void> {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, '#/triage');
  const pane = inspector(page);
  const row = page.getByRole('grid', { name: 'Proposals' }).getByRole('row').filter({ hasText: LONG });
  await row.click();
  await expect(pane.getByRole('button', { name: 'Accept' })).toBeVisible();
}

/** Nothing stands over `text`: it is what is painted at its middle. */
const isSeen = (page: Page, text: string) =>
  expect
    .poll(() =>
      inspector(page)
        .getByText(text)
        .evaluate((it) => {
          const { left, top, bottom, width, height } = it.getBoundingClientRect();
          const inWindow = top >= 0 && bottom <= window.innerHeight;
          return inWindow && it.contains(document.elementFromPoint(left + width / 2, top + height / 2));
        }),
    )
    .toBe(true);

const CHANGED = 'It changed while you were reading. This is how it is now.';

test('a proposal that changes under an open decline is only declined once the reader has read it', async ({ page }) => {
  const id = propose(LONG);
  world.app.cli('annotate', id, 'Proceed as intended');
  await openIt(page);
  await page.keyboard.press('x');
  const field = inspector(page).getByRole('textbox', { name: 'Why not (optional)' });
  await expect(field).toBeFocused();
  await page.keyboard.type('Not this year');
  world.app.cli('annotate', id, '--edit', '1', 'Stop, decision changed');
  await isSeen(page, CHANGED);
  await isSeen(page, 'I have read it');
  await expect(field).toBeFocused();
  await expect(field).toHaveValue('Not this year');
  await page.keyboard.press('Enter');
  await expect(inspector(page).getByText(CHANGED)).toBeVisible();
  expect(status(id)).toBe('triage');
  await page.keyboard.press('Tab');
  await expect(inspector(page).getByRole('button', { name: 'I have read it' })).toBeFocused();
  // The press that says so is not the one that decides, however long it is held.
  for (let press = 0; press < 4; press += 1) await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  await expect(field).toBeFocused();
  await expect(field).toHaveValue('Not this year');
  expect(status(id)).toBe('triage');
  await page.keyboard.press('Enter');
  await expect.poll(() => status(id)).toBe('cancelled');
});

test('a duplicate picked from the matches changes nothing while the change is unread', async ({ page }) => {
  const id = propose(LONG);
  await openIt(page);
  await page.keyboard.press('u');
  await page.keyboard.type('Find these birds');
  const matches = inspector(page).getByRole('list', { name: 'Matches' }).getByRole('button');
  await expect(matches).toHaveCount(5);
  await page.keyboard.press('Enter');
  await expect(matches.first()).toBeFocused();
  world.app.cli('modify', id, '+unread');
  await isSeen(page, CHANGED);
  await expect(matches.first()).toBeFocused();
  await page.keyboard.press('Enter');
  expect(status(id)).toBe('triage');
  await inspector(page).getByRole('button', { name: 'I have read it' }).click();
  await expect(inspector(page).getByRole('textbox', { name: 'The task it repeats' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(matches.first()).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(() => status(id)).toBe('cancelled');
});

test('a duplicate that is refused says why where the focus is, in the field', async ({ page }) => {
  const id = propose(LONG);
  world.app.cli('claim', id, '--holder', 'agent-review', '--lease', '30m');
  await openIt(page);
  const sent = await hold(page, 'task.triage');
  sent.release();
  await page.keyboard.press('u');
  await page.keyboard.type('Find these birds');
  const matches = inspector(page).getByRole('list', { name: 'Matches' }).getByRole('button');
  await expect(matches).toHaveCount(5);
  await matches.last().focus();
  await page.keyboard.press('Enter');
  await expect(inspector(page).getByRole('alert')).toContainText('agent-review');
  await isSeen(page, 'is claimed by');
  await expect(inspector(page).getByRole('textbox', { name: 'The task it repeats' })).toBeFocused();
  expect(sent.count).toBe(1);
  expect(status(id)).toBe('triage');
});
