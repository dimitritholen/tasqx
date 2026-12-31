import type { Page } from '@playwright/test';

import { expect, inspector, scratchApp, sent, test } from './harness';

/** Undo and redo from the desktop against a real daemon: the keys, the button and what they say (D395). */

const world = scratchApp((seed) => {
  for (const title of ['Write the brief', 'Call the printer', 'Order the paper', 'Book the room']) seed.cli('add', title); // #1 to #4
});

const bar = (page: Page) => page.locator('.step-bar');
const said = (page: Page) => bar(page).getByRole('status');
const undo = (page: Page) => bar(page).getByRole('button', { name: 'Undo' });
const row = (page: Page, title: string) => page.getByRole('grid', { name: 'Tasks' }).getByRole('row').filter({ hasText: title });
const statusOf = (id: number) => world.app.json<{ status: string }>('show', String(id)).status;
const press = (page: Page, name: RegExp | string) => inspector(page).getByRole('button', { name }).first().click();

async function open(page: Page, id: number, title: string): Promise<void> {
  await world.app.open(page, `#/tasks?sel=${id}`);
  await expect(row(page, title)).toBeVisible();
  if (!(await inspector(page).isVisible())) await page.keyboard.press('i');
  await expect(inspector(page).getByRole('heading', { level: 2, name: title })).toBeVisible();
}

test('the button takes back its own step after a later change, and the list and the pane follow', async ({ page }) => {
  await open(page, 1, 'Write the brief');
  await press(page, 'Done');
  await expect(said(page)).toHaveText('Done #1 “Write the brief”');
  await expect(row(page, 'Write the brief')).toHaveCount(0);
  world.app.cli('annotate', '2', 'Asked for a price');
  await undo(page).click();
  await expect(said(page)).toHaveText('Undone: Done #1 “Write the brief”');
  await expect(row(page, 'Write the brief')).toBeVisible();
  await expect(press(page, /^Start #1/)).resolves.toBeUndefined();
  await expect(said(page)).toHaveText('Started #1 “Write the brief”');
  await press(page, /^Stop #1/);
  await expect(said(page)).toHaveText('Stopped #1 “Write the brief”');
  expect(world.app.cli('show', '2')).toContain('Asked for a price');
});

test('Ctrl+Z pressed quickly goes back that many steps, whoever of the same person made them, and Ctrl+Y brings them again', async ({ page }) => {
  await open(page, 3, 'Order the paper');
  world.app.cli('done', '2');
  world.app.cli('done', '3');
  world.app.cli('done', '4');
  await expect(row(page, 'Book the room')).toHaveCount(0);
  const answered = sent(page, 'event.revert', 3);
  await page.keyboard.down('ControlOrMeta');
  for (let n = 0; n < 3; n += 1) await page.keyboard.press('z');
  await page.keyboard.up('ControlOrMeta');
  await answered;
  await expect(said(page)).toHaveText('Undone: Done #2 “Call the printer”');
  for (const title of ['Call the printer', 'Order the paper', 'Book the room']) await expect(row(page, title)).toBeVisible();
  await page.keyboard.press('ControlOrMeta+y');
  await expect(said(page)).toHaveText('Redone: Done #2 “Call the printer”');
  await page.keyboard.press('ControlOrMeta+Shift+Z');
  await expect(said(page)).toHaveText('Redone: Done #3 “Order the paper”');
  expect([2, 3, 4].map(statusOf)).toEqual(['done', 'done', 'pending']);
  await undo(page).click();
  await expect(said(page)).toHaveText('Undone: Done #3 “Order the paper”');
});

test('in a text field the keys edit the text', async ({ page }) => {
  await open(page, 4, 'Book the room');
  await page.keyboard.press('n');
  const title = page.getByRole('textbox', { name: 'Title' });
  await title.pressSequentially('Paint');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(title).not.toHaveValue('Paint');
  await expect(said(page)).toBeEmpty();
  expect(statusOf(2)).toBe('done');
});

test('a refusal says why, changes nothing, and is not under the pane of a small window', async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 520 });
  await open(page, 4, 'Book the room');
  await press(page, 'Done');
  await expect(undo(page)).toBeVisible();
  world.app.cli('reopen', '4');
  await undo(page).click();
  await expect(said(page)).toHaveText('Reopened #4 “Book the room” later, so this cannot be undone. Nothing was changed.');
  await expect(bar(page)).toHaveClass(/refused/);
  expect(statusOf(4)).toBe('pending');
  const dismiss = bar(page).getByRole('button', { name: 'Dismiss this message' });
  await dismiss.click();
  await expect(said(page)).toBeEmpty();
});

test('every change of a task has the button, but a reopen, which cannot be undone', async ({ page }) => {
  await open(page, 4, 'Book the room');
  const pane = inspector(page);
  await pane.getByPlaceholder('Add an annotation').fill('Ask for a projector');
  await page.keyboard.press('Control+Enter');
  await expect(said(page)).toHaveText('Annotated #4 “Book the room”');
  await expect(undo(page)).toBeVisible();
  await press(page, 'Edit');
  await pane.getByRole('textbox', { name: 'Title' }).fill('Book the big room');
  await pane.getByRole('button', { name: 'Save' }).click();
  await expect(said(page)).toHaveText('Changed #4 “Book the big room”: title');
  await expect(undo(page)).toBeVisible();
  await pane.getByRole('button', { name: 'More actions for #4' }).click();
  await pane.getByRole('menuitem', { name: 'Cancel task…' }).click();
  await page.keyboard.press('ControlOrMeta+z');
  await pane.getByRole('button', { name: 'Cancel task' }).click();
  await expect(said(page)).toHaveText('Cancelled #4 “Book the big room”');
  await undo(page).click();
  await expect(said(page)).toHaveText('Undone: Cancelled #4 “Book the big room”');
  await press(page, 'Done');
  await expect(undo(page)).toBeVisible();
  await press(page, 'Reopen');
  await expect(said(page)).toHaveText('Reopened #4 “Book the big room”');
  await expect(undo(page)).toHaveCount(0);
  expect(statusOf(4)).toBe('pending');
});

test('the activity list shows the undo of a start as one line', async ({ page }) => {
  await world.app.open(page);
  const lines = page.getByRole('region', { name: 'Activity' }).getByRole('listitem');
  await expect(lines.first()).toBeVisible();
  world.app.cli('start', '4');
  await expect(lines.first()).toContainText('Started #4');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(lines.first()).toContainText('Undid a change to #4');
  await expect(lines.nth(1)).toContainText('Started #4');
});

test('one step with two changes is undone as one line, a second press as another', async ({ page }) => {
  await world.app.open(page);
  const lines = page.getByRole('region', { name: 'Activity' }).getByRole('listitem');
  await expect(lines.first()).toBeVisible();
  world.app.cli('annotate', '4', 'Before it');
  world.app.cli('modify', '4', '!H', '+big');
  await expect(lines.first()).toContainText('#4');
  const answered = sent(page, 'event.revert', 2);
  await page.keyboard.down('ControlOrMeta');
  for (let n = 0; n < 2; n += 1) await page.keyboard.press('z');
  await page.keyboard.up('ControlOrMeta');
  await answered;
  for (const n of [0, 1]) await expect(lines.nth(n)).toContainText('Undid a change to #4');
  await expect(lines.nth(2)).not.toContainText('Undid');
});

test('an undo in the CLI takes the button away, and a note that moves back counts both tasks', async ({ page }) => {
  await open(page, 4, 'Book the big room');
  await press(page, 'Done');
  await expect(undo(page)).toBeVisible();
  world.app.cli('undo');
  await expect(undo(page)).toHaveCount(0);
  await expect(said(page)).toHaveText('Done #4 “Book the big room”');
  const { annotations } = world.app.json<{ annotations: { id: string }[] }>('show', '4');
  world.app.cli('annotate', '4', '--move', annotations[0]!.id, '--to', '1');
  await page.keyboard.press('ControlOrMeta+z');
  await expect(said(page)).toHaveText('Undone: Moved a note to #1 “Write the brief”, and 1 more task');
});
