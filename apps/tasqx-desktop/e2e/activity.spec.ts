import type { Page } from '@playwright/test';

import { expect, inspector, scratchApp, test } from './harness';

/** A row in Activity opens the task it names, whatever its state (task 210). */

const world = scratchApp((seed) => {
  seed.cli('add', 'Write the brief'); // #1
  seed.cli('add', 'Wait for the brief'); // #2 blocked by #1
  seed.cli('dep', '2', '1');
  seed.cli('add', 'Maybe add dark mode', '--triage'); // #3 triage
  seed.cli('add', 'Tidy the inbox'); // #4 done
  seed.cli('done', '4');
});

const activity = (page: Page) => page.getByRole('region', { name: 'Activity' });
const shown = (page: Page, title: string) => inspector(page).getByRole('heading', { level: 2, name: title });

test('a done, a blocked and a triage task open in the pane by click', async ({ page }) => {
  await world.app.open(page);
  for (const [id, title] of [['4', 'Tidy the inbox'], ['2', 'Wait for the brief'], ['3', 'Maybe add dark mode']] as const) {
    await activity(page).getByRole('button', { name: `Open #${id}`, exact: true }).first().click();
    await expect(shown(page, title)).toBeVisible();
  }
});

test('by keyboard too, and Esc goes back to the row', async ({ page }) => {
  await world.app.open(page);
  const link = activity(page).getByRole('button', { name: 'Open #4' }).first();
  await link.focus();
  await page.keyboard.press('Enter');
  await expect(shown(page, 'Tidy the inbox')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(inspector(page)).toBeHidden();
  await expect(link).toBeFocused();
});

test('a task that an undo took away has no link, and its row says so', async ({ page }) => {
  world.app.cli('add', 'Water the plants', '--due', 'tomorrow', '--repeat', 'every 3 days'); // #5
  world.app.cli('done', '5'); // makes #6
  await world.app.open(page);
  const rows = activity(page).getByRole('listitem');
  await expect(rows.first()).toContainText('Done #5');
  // The next occurrence is part of that line (D397).
  const next = activity(page).getByRole('button', { name: 'Open #6' });
  await expect(next).toHaveCount(0);
  const { steps } = world.app.json<{ steps: { step: number }[] }>('undo', '--list');
  // The list reads 20 events: with these and the undo, the completion is the first one that it leaves out.
  for (let n = 0; n < 18; n += 1) world.app.cli('annotate', '1', `Note ${n}`);
  world.app.cli('undo', String(steps[0]!.step));
  await expect(rows.filter({ hasText: 'a removed task' })).toHaveCount(1);
  await expect(next).toHaveCount(0);
  await activity(page).getByRole('button', { name: 'Open #5' }).first().click();
  await expect(shown(page, 'Water the plants')).toBeVisible();
});
