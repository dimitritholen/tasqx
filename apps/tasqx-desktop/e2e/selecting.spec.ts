import type { Page } from '@playwright/test';

import { expect, hold, inspector, scratchApp, test } from './harness';

/** Several tasks at once against a real daemon: choosing them, the question, one step and its undo (D397). */

const world = scratchApp((seed) => {
  for (const title of ['Write the brief', 'Call the printer', 'Order the paper', 'Book the room', 'Send the invoices']) seed.cli('add', title); // #1 to #5
  seed.cli('add', 'Paint the wall', '+wall'); // #6
  seed.cli('add', 'Hang the picture', '+wall'); // #7
  seed.cli('dep', '7', '5');
  seed.bulk(['Bulk 1', '+bulk'], Array.from({ length: 59 }, (_, at) => `Bulk ${at + 2}`)); // #8 to #67
  seed.cli('init', 'house');
  seed.cli('init', 'old  house');
});

const grid = (page: Page) => page.getByRole('grid', { name: 'Tasks' });
const row = (page: Page, title: string) => grid(page).getByRole('row').filter({ has: page.getByText(title, { exact: true }) });
const count = (page: Page) => page.getByTestId('selection-count');
const said = (page: Page) => page.locator('.step-bar').getByRole('status');
const question = (page: Page) => inspector(page).getByRole('group', { name: /tasks/ });
const button = (page: Page, name: string | RegExp) => inspector(page).getByRole('button', { name });
const statusOf = (id: number) => world.app.json<{ status: string }>('show', String(id)).status;
const byTitle = '#/tasks?sort=short_id&filter=';

test('Ctrl and Shift choose rows, no row moves, and one yes, one Undo and one Ctrl+Y are of all of them', async ({ page }) => {
  await world.app.open(page, `${byTitle}%40working%20-bulk&sel=1`);
  const before = await row(page, 'Order the paper').boundingBox();
  await row(page, 'Order the paper').click({ modifiers: ['ControlOrMeta'] });
  await expect(count(page)).toHaveText('2 selected');
  expect(await row(page, 'Order the paper').boundingBox()).toEqual(before);
  await row(page, 'Book the room').click({ modifiers: ['Shift'] });
  await expect(count(page)).toHaveText('3 selected');
  expect(await page.evaluate(() => getSelection()?.toString())).toBe('');
  await page.keyboard.press('d');
  await expect(question(page)).toContainText('Mark 3 tasks done?');
  await expect(question(page)).toContainText('Order the paper');
  await button(page, 'Mark done').click();
  await expect(said(page)).toHaveText('Done 3 tasks');
  await expect(row(page, 'Book the room')).toHaveCount(0);
  await expect(count(page)).toBeEmpty();
  expect([1, 2, 3, 4].map(statusOf)).toEqual(['done', 'pending', 'done', 'done']);
  await page.locator('.step-bar').getByRole('button', { name: 'Undo' }).click();
  await expect(said(page)).toHaveText('Undone: Done 3 tasks');
  expect([1, 3, 4].map(statusOf)).toEqual(['pending', 'pending', 'pending']);
  await page.keyboard.press('ControlOrMeta+y');
  await expect(said(page)).toHaveText('Redone: Done 3 tasks');
  expect([1, 3, 4].map(statusOf)).toEqual(['done', 'done', 'done']);
  await page.keyboard.press('ControlOrMeta+z');
  await expect(said(page)).toHaveText(/^Undone: /);
  await page.keyboard.press('g');
  await page.keyboard.press('d');
  const lines = page.locator('.activity-item');
  await expect(lines.nth(0)).toContainText(/Undid a change to #\d and 2 more tasks/);
});

test('a task that refuses is named, and the rest goes on without it', async ({ page }) => {
  await world.app.open(page, `${byTitle}%2Bwall&sel=6`);
  await row(page, 'Hang the picture').click({ modifiers: ['ControlOrMeta'] });
  // The check mark of the row does not touch the sign of its state.
  const room = await row(page, 'Hang the picture').evaluate((node) => {
    const mark = getComputedStyle(node, '::before');
    const sign = node.querySelector('[aria-label="blocked"]')!.getBoundingClientRect().left - node.getBoundingClientRect().left;
    return sign - parseFloat(mark.left) - parseFloat(mark.width);
  });
  expect(room).toBeGreaterThanOrEqual(2);
  await row(page, 'Paint the wall').press('d');
  await expect(question(page)).toContainText('blocked by #5');
  await expect(question(page)).not.toContainText('force');
  await expect(button(page, 'Mark done')).toBeDisabled();
  await button(page, 'Take #7 out of the selection').click();
  await expect(count(page)).toBeEmpty();
  await expect(inspector(page).getByRole('heading', { level: 2 })).toHaveText('Paint the wall');
  expect([6, 7].map(statusOf)).toEqual(['pending', 'pending']);
});

test('fields and tags of several tasks change in one step, and one Undo takes back all of it', async ({ page }) => {
  const read = (id: number) => world.app.json<{ project: string | null; due: string | null; tags: string[] }>('show', String(id));
  await world.app.open(page, `${byTitle}%2Bwall&sel=6`);
  await row(page, 'Hang the picture').click({ modifiers: ['ControlOrMeta'] });
  await page.getByRole('button', { name: 'Change the 2 selected tasks' }).click();
  // Both of its spaces are there to be read.
  await inspector(page).getByLabel('Project').selectOption('“old  house”');
  await inspector(page).getByLabel('Due').fill('none');
  await button(page, 'Change…').click();
  expect(await question(page).innerText()).toContain('Project: “old  house”');
  await expect(question(page)).toContainText('No due date');
  await button(page, 'Keep them').click();
  await inspector(page).getByLabel('Project').selectOption('house');
  await inspector(page).getByLabel('Due').fill('2027-03-05');
  await inspector(page).getByLabel('Add tags').fill('+paint');
  expect((await inspector(page).getByLabel('+wall').boundingBox())!.width).toBeLessThan(24);
  await inspector(page).getByLabel('+wall').check();
  await button(page, 'Change…').click();
  for (const line of ['Change 2 tasks?', 'Project: “house”', 'Due: 2027-03-05', 'Add +paint', 'Remove +wall']) await expect(question(page)).toContainText(line);
  expect(read(6).project).toBeNull();
  await button(page, 'Change tasks').click();
  await expect(said(page)).toHaveText('Changed 2 tasks: tags, project, due');
  for (const id of [6, 7]) expect(read(id)).toMatchObject({ project: 'house', tags: ['paint'], due: expect.stringContaining('2027-03-05') });
  // They have left the list of +wall, and so the selection.
  await expect(count(page)).toBeEmpty();
  await page.keyboard.press('g');
  await page.keyboard.press('d');
  await expect(page.locator('.activity-item').first()).toContainText(/Changed #\d and 1 more task: tags, due, project/);
  await page.keyboard.press('ControlOrMeta+z');
  await expect(said(page)).toHaveText('Undone: Changed 2 tasks: tags, project, due');
  await expect(page.locator('.activity-item').first()).toContainText(/Undid a change to #\d and 1 more task/);
  for (const id of [6, 7]) expect(read(id)).toMatchObject({ project: null, due: null, tags: ['wall'] });
});

test('Ctrl+A takes all pages of the filter, what leaves the list leaves the selection, and the question names twenty', async ({ page }) => {
  await world.app.open(page, `${byTitle}%40working%20%2Bbulk`);
  await row(page, 'Bulk 1').click();
  await page.keyboard.press('ControlOrMeta+a');
  await expect(count(page)).toHaveText('All 60 selected');
  await page.keyboard.press(']');
  await expect(row(page, 'Bulk 60')).toHaveAttribute('aria-selected', 'true');
  world.app.cli('done', '8');
  await expect(count(page)).toHaveText('All 59 selected');
  await page.getByRole('button', { name: 'Change the 59 selected tasks' }).click();
  await button(page, 'Cancel tasks').click();
  await expect(question(page)).toContainText('and 39 more');
  await expect(button(page, 'Cancel tasks')).toBeEnabled();
  world.app.cli('modify', '9', '!H');
  await button(page, 'Cancel tasks').click();
  await expect(question(page)).toContainText('It changed while you were reading');
  expect(statusOf(10)).toBe('pending');
  await button(page, 'I have read it').click();
  await button(page, 'Cancel tasks').click();
  await expect(said(page)).toHaveText('Cancelled 59 tasks');
  expect([8, 9, 67].map(statusOf)).toEqual(['done', 'cancelled', 'cancelled']);
});

test('at the smallest window the count and its buttons are on the screen, and the pane opens on them', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, `${byTitle}-bulk&sel=1`);
  await page.keyboard.press('j');
  await page.keyboard.press('Shift+ArrowDown');
  await expect(count(page)).toHaveText('2 selected');
  const change = page.getByRole('button', { name: 'Change the 2 selected tasks' });
  await expect(change).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole('button', { name: 'Clear the selection' })).toBeInViewport({ ratio: 1 });
  await change.click();
  await expect(button(page, /^Done/)).toBeInViewport({ ratio: 1 });
  const title = inspector(page).getByText('2 tasks selected');
  await expect(title.filter({ visible: true })).toHaveCount(1);
  // Scrolled down, a line that says how many stays over the fields, under the button that closes the pane.
  await button(page, 'Change…').scrollIntoViewIfNeeded();
  await expect(title).toBeInViewport({ ratio: 1 });
  const left = (text: string) => inspector(page).getByText(text, { exact: true }).evaluate((node) => {
    const words = document.createRange();
    words.selectNodeContents(node);
    return words.getBoundingClientRect().left;
  });
  expect(await left('Remove tags')).toBe(await left('Add tags'));
});

test('at the smallest window it is said too that all tasks are still being selected', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, `${byTitle}-bulk&sel=1`);
  await page.keyboard.press('j');
  const list = await hold(page, 'task.list');
  await page.keyboard.press('ControlOrMeta+a');
  await expect(count(page)).toHaveText('Selecting all…');
  await expect(count(page)).toBeInViewport({ ratio: 1 });
  list.release();
  await expect(count(page)).toHaveText(/^All \d+ selected$/);
});
