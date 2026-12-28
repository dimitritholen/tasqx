import type { Page } from '@playwright/test';

import { expect, scratchApp, test } from './harness';

/** Ctrl+K and the Tasks header against the real daemon (task #743): its filter, its index and its sort keys. */

const world = scratchApp((seed) => {
  seed.cli('init', 'move');
  seed.cli('add', 'Write the jaarplan', 'project:move', 'due:yesterday'); // #1
  seed.cli('add', 'Call the printer', 'project:move'); // #2
  seed.cli('annotate', '2', 'The brochure needs thick paper, see "colours" and #1.');
  seed.cli('add', 'Paint the "status:done" sign', 'project:move'); // #3
  seed.cli('done', '3');
  seed.cli('add', 'Read due.before:today in the manual (again)', 'project:move'); // #4, while #1 is due before today
});

const palette = (page: Page) => page.getByRole('dialog', { name: 'Command palette' });

async function search(page: Page, words: string): Promise<void> {
  await page.keyboard.press('ControlOrMeta+k');
  await palette(page).getByRole('combobox', { name: 'Command' }).fill(words);
}

for (const [by, words, title] of [
  ['title', 'jaarp', 'Write the jaarplan'],
  ['number', '#2', 'Call the printer'],
  ['bare number', '2', 'Call the printer'],
  ['the start of a word in a note', 'thick pap', 'Call the printer'],
  ['a filter term in its title, and not by what that means', 'due.before:today', 'Read due.before:today'],
  ['a bracket', '(', 'Read due.before:today'],
  ['words the filter language knows', '"status:done" sign', 'Paint the "status:done" sign'],
] as const) {
  test(`the palette finds a task by ${by} and opens it on Tasks`, async ({ page }) => {
    await world.app.open(page, '#/notes');
    await search(page, words);
    const found = palette(page).getByRole('option').filter({ hasText: '#' });
    await expect(found).toHaveCount(1);
    await expect(found).toContainText(title);
    await expect(found).toContainText('move');
    await page.keyboard.press('Enter');
    await expect(palette(page)).toBeHidden();
    await expect(page).toHaveURL(/#\/tasks\?sel=\d+$/);
    await expect(page.getByRole('complementary', { name: 'Inspector' }).getByRole('heading', { level: 2 })).toContainText(title);
  });
}

test('the counts over the list are of the filtered list', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=project:move');
  const bar = page.locator('.topbar-summary');
  await expect(bar).toContainText('1 overdue');
  await page.getByRole('textbox', { name: 'Filter' }).fill('status:done');
  await page.keyboard.press('Enter');
  await expect(bar).toHaveText('Custom view1 task');
});
