import type { Page } from '@playwright/test';

import { expect, inspector, scratchApp, test } from './harness';

/** Whoever works with the keyboard keeps their place in the list: after a question, after Clear, and when the pane closes (D397). */

const world = scratchApp((seed) => {
  seed.bulk(['Row 1', '+row'], Array.from({ length: 11 }, (_, at) => `Row ${at + 2}`)); // #1 to #12
  seed.cli('dep', '10', '12');
});

const grid = (page: Page) => page.getByRole('grid', { name: 'Tasks' });
const row = (page: Page, id: number) => grid(page).getByRole('row').filter({ has: page.getByText(`Row ${id}`, { exact: true }) });
const count = (page: Page) => page.getByTestId('selection-count');
const question = (page: Page) => inspector(page).getByRole('group', { name: /tasks/ });
const title = (page: Page, name: string) => inspector(page).getByRole('heading', { level: 2, name });

/** Rows 2, 3 and 4, with the focus on the last. */
async function selectThree(page: Page): Promise<void> {
  await row(page, 2).click();
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('Shift+ArrowDown');
  await expect(count(page)).toHaveText('3 selected');
  await expect(row(page, 4)).toBeFocused();
}

/** The next key goes on from row 4, with the selection as it was. */
async function goesOnFromFour(page: Page): Promise<void> {
  await expect(row(page, 4)).toBeFocused();
  await page.keyboard.press('Shift+ArrowDown');
  await expect(count(page)).toHaveText('4 selected');
  await page.keyboard.press('ControlOrMeta+ArrowDown');
  await expect(row(page, 6)).toBeFocused();
}

test.beforeEach(({ page }) => world.app.open(page, '#/tasks?sort=short_id&filter=status:pending'));

for (const key of ['Enter', 'Escape']) {
  for (const pane of ['closed', 'open']) {
    test(`${key} on a question asked from the list, with the pane ${pane}, gives the row its focus back`, async ({ page }) => {
      await selectThree(page);
      if (pane === 'open') {
        await page.keyboard.press('i');
        await expect(title(page, '3 tasks selected')).toBeVisible();
      }
      await page.keyboard.press('d');
      await expect(question(page).getByRole('button', { name: 'Keep them' })).toBeFocused();
      await page.keyboard.press(key);
      await expect(question(page)).toHaveCount(0);
      await goesOnFromFour(page);
    });
  }
}

test('a question asked in the pane leaves the focus in the pane', async ({ page }) => {
  await selectThree(page);
  await page.keyboard.press('i');
  const done = inspector(page).getByRole('button', { name: /^Done/ });
  await done.focus();
  await page.keyboard.press('Enter');
  await expect(question(page).getByRole('button', { name: 'Keep them' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(done).toBeFocused();
});

test('Clear gives the focus back to the row, also when Escape takes the button away', async ({ page }) => {
  for (const key of ['Enter', 'Escape']) {
    await selectThree(page);
    await page.getByRole('button', { name: 'Clear the selection' }).focus();
    await page.keyboard.press(key);
    await expect(count(page)).toBeEmpty();
    await expect(row(page, 4)).toBeFocused();
    await page.keyboard.press('Shift+ArrowDown');
    await expect(count(page)).not.toBeEmpty();
    await page.keyboard.press('Escape');
  }
});

test('a question that closes because one task is left gives the row its focus back', async ({ page }) => {
  await row(page, 9).click();
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('d');
  await inspector(page).getByRole('button', { name: 'Take #10 out of the selection' }).focus();
  await page.keyboard.press('Enter');
  await expect(count(page)).toBeEmpty();
  await expect(row(page, 10)).toBeFocused();
});

test('after a yes the focus is on the nearest row that is left', async ({ page }) => {
  await selectThree(page);
  await page.keyboard.press('d');
  const yes = question(page).getByRole('button', { name: 'Mark done' });
  await expect(yes).toBeEnabled();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  for (const id of [2, 3, 4]) await expect(row(page, id)).toHaveCount(0);
  await expect(row(page, 5)).toBeFocused();
  await page.keyboard.press('Shift+ArrowDown');
  await expect(count(page)).toHaveText('2 selected');
  for (const id of [5, 6]) await expect(row(page, id)).toHaveAttribute('aria-selected', 'true');
  world.app.cli('undo');
});

const CLOSED_BY = {
  i: (page: Page) => page.keyboard.press('i'),
  'the X': (page: Page) => inspector(page).getByRole('button', { name: 'Close pane' }).click(),
  Change: (page: Page) => page.getByRole('button', { name: 'Change the 3 selected tasks' }).click(),
};

for (const [name, close] of Object.entries(CLOSED_BY)) {
  test(`the pane closed with ${name} gives the focus to the row that had it last`, async ({ page }) => {
    await selectThree(page);
    // Opened with a button that goes when another selection begins.
    await page.getByRole('button', { name: 'Change the 3 selected tasks' }).click();
    await expect(title(page, '3 tasks selected')).toBeVisible();
    await selectThree(page);
    await close(page);
    await expect(inspector(page)).toHaveCount(0);
    await goesOnFromFour(page);
  });
}

test('the pane opened with its button in the bar gives the focus to the row too', async ({ page }) => {
  await selectThree(page);
  await page.getByRole('button', { name: 'Show inspector' }).click();
  await inspector(page).getByRole('button', { name: 'Close pane' }).click();
  await goesOnFromFour(page);
});

test('the pane closed with Escape gives the focus to the row that had it last, not to the one that opened it', async ({ page }) => {
  await row(page, 2).click();
  await page.keyboard.press('Enter');
  await expect(title(page, 'Row 2')).toBeVisible();
  await page.keyboard.press('j');
  await page.keyboard.press('ControlOrMeta+ArrowDown');
  await expect(row(page, 4)).toBeFocused();
  await inspector(page).getByRole('button', { name: 'Close pane' }).focus();
  await page.keyboard.press('Escape');
  await expect(inspector(page)).toHaveCount(0);
  await expect(row(page, 4)).toBeFocused();
  // Row 3 is the open one, and the range starts there.
  await page.keyboard.press('Shift+ArrowDown');
  await expect(count(page)).toHaveText('3 selected');
});
