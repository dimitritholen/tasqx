import type { Page } from '@playwright/test';

import { expect, hold, inspector, scratchApp, test } from './harness';

/** Going ahead on a task that somebody else has claimed: asked first, and only past that claim (D376). */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
});

interface Shown {
  status: string;
  claimed_by: string | null;
}

const show = (id: string) => world.app.json<Shown>('show', id);
const ask = (page: Page, who = 'builder-2') => page.getByRole('group', { name: `${who} is working on` });

/** A task that `builder-2` has claimed, or nobody yet. */
function add(title: string, claimed = true): string {
  const id = String(world.app.json<{ short_id: number }>('add', title).short_id);
  if (claimed) world.app.cli('claim', id, '--holder', 'builder-2');
  return id;
}

async function openPane(page: Page, id: string): Promise<void> {
  await world.app.open(page, `#/tasks?sel=${id}`);
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('button', { name: 'Done' })).toBeVisible();
}

for (const [press, yes, after] of [
  ['Done', 'Mark it done', { status: 'done', claimed_by: null }],
  ['Start', 'Start it', { status: 'active', claimed_by: null }],
] as const) {
  test(`${press} asks first, and the yes goes ahead`, async ({ page }) => {
    const id = add(`${press} on what builder-2 has`);
    await openPane(page, id);
    await inspector(page).getByRole('button', { name: press }).click();
    await expect(ask(page)).toContainText('builder-2 is working on this task.');
    await expect(ask(page).getByRole('button', { name: 'Leave it' })).toBeFocused();
    expect(show(id)).toMatchObject({ status: 'pending', claimed_by: 'builder-2' });
    await ask(page).getByRole('button', { name: yes }).click();
    await expect(ask(page)).toBeHidden();
    await expect.poll(() => show(id)).toMatchObject(after);
  });
}

test('Stop and Cancel go past a claim after a yes too', async ({ page }) => {
  const id = add('Runs for builder-2');
  world.app.cli('start', id, '--holder', 'builder-2');
  await openPane(page, id);
  await inspector(page).getByRole('button', { name: `Stop #${id}` }).click();
  await ask(page).getByRole('button', { name: 'Stop it' }).click();
  await expect.poll(() => show(id).status).toBe('pending');
  expect(show(id).claimed_by).toBe('builder-2');

  await inspector(page).getByRole('button', { name: `More actions for #${id}` }).click();
  await inspector(page).getByRole('menuitem', { name: 'Cancel task…' }).click();
  const cancel = inspector(page).getByRole('group', { name: `Cancel #${id}` });
  await expect(cancel).toContainText(`builder-2 is working on this task. Cancel #${id} anyway?`);
  await cancel.getByRole('button', { name: 'Cancel task' }).click();
  await expect.poll(() => show(id).status).toBe('cancelled');
});

test('a claim that came, and one that changed hands under the question, are asked about by name', async ({ page }) => {
  const id = add('Claimed under the reader', false);
  await openPane(page, id);
  const done = await hold(page, 'task.done');
  await inspector(page).getByRole('button', { name: 'Done' }).click();
  await expect.poll(() => done.count).toBe(1);
  world.app.cli('claim', id, '--holder', 'builder-2');
  done.release();
  await expect(ask(page)).toBeVisible();
  world.app.cli('release', id, '--holder', 'builder-2');
  world.app.cli('claim', id, '--holder', 'builder-3');
  await ask(page).getByRole('button', { name: 'Mark it done' }).click();
  await expect(ask(page, 'builder-3')).toBeVisible();
  expect(show(id)).toMatchObject({ status: 'pending', claimed_by: 'builder-3' });
});

for (const [width, height] of [[1280, 800], [640, 480]] as const) {
  test(`a key on a row asks over the list, in sight and by keyboard alone, at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const id = add(`Ship the pricing page at ${width}`);
    await world.app.open(page, `#/tasks?sel=${id}`);
    const row = page.locator(`[role="row"][data-short-id="${id}"]`);
    await row.focus();
    await page.keyboard.press('d');
    await expect(ask(page)).toContainText(`#${id} “Ship the pricing page at ${width}”. Mark it done anyway?`);
    await expect(ask(page)).toBeInViewport({ ratio: 1 });
    await page.keyboard.press('Escape');
    await expect(ask(page)).toBeHidden();
    await expect(row).toBeFocused();
    expect(show(id).status).toBe('pending');

    await page.keyboard.press('d');
    await expect(ask(page).getByRole('button', { name: 'Leave it' })).toBeFocused();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await expect.poll(() => show(id).status).toBe('done');
  });
}
