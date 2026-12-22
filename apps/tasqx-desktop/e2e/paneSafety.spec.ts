import type { Page } from '@playwright/test';
import { randomUUID } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { expect, hold, inspector, scratchApp, test } from './harness';

/** The task pane never writes to another task or item than the one it showed, and never loses text (D329). */

const LONG =
  'Move every customer on a legacy monthly plan to the new pricing without changing what they pay before their next renewal date';

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'First task', 'project:alpha'); // #1
  seed.cli('add', LONG, 'project:alpha'); // #2
  seed.cli('annotate', '2', 'one finding');
});

interface Shown {
  id: string;
  short_id: number;
  title: string;
  annotations: { body: string }[];
}

const show = (ref: string) => world.app.json<Shown>('show', ref);
const bodies = (ref: string) => show(ref).annotations.map((note) => note.body);

/** Add a task from the terminal and open it in the pane. */
async function opened(page: Page, title: string): Promise<string> {
  const id = String(world.app.json<{ short_id: number }>('add', title).short_id);
  await world.app.open(page, `#/tasks?sel=${id}`);
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('heading', { level: 2, name: title })).toBeVisible();
  return id;
}

/** A task whose number `giveAway` lets go of and gives to another: one that comes back, and is then taken back, is the only way. */
function passing(): { id: string; giveAway: () => void } {
  const first = world.app.json<{ short_id: number }>('add', 'Goes away', '--due', 'tomorrow', '--repeat', 'every 3 days').short_id;
  world.app.cli('done', String(first));
  const id = String(first + 1);
  function giveAway(): void {
    const like = world.app.json<{ tasks: Shown[] }>('export').tasks.find((task) => task.short_id === 1);
    world.app.cli('undo');
    const file = join(world.app.daemon.scratch, `reuse-${randomUUID()}.json`);
    writeFileSync(file, JSON.stringify([{ ...like, id: randomUUID(), short_id: Number(id), title: 'Has its number now' }]));
    world.app.cli('import', file);
    expect(show(id).title).toBe('Has its number now');
  }
  return { id, giveAway };
}

/** Text at twice its size, as a system setting would make it. */
async function doubleText(page: Page): Promise<void> {
  await page.evaluate(() => {
    const root = document.documentElement;
    const now = getComputedStyle(root);
    const sizes = [...document.styleSheets]
      .flatMap((sheet) => [...sheet.cssRules])
      .flatMap((rule) => (rule instanceof CSSStyleRule ? [...rule.style] : []))
      .filter((name) => name.startsWith('--fs-'));
    for (const name of new Set(sizes)) root.style.setProperty(name, `${2 * parseFloat(now.getPropertyValue(name))}px`);
  });
}

test('a task that takes the number of the one in the pane gets nothing that was meant for the other', async ({ page }) => {
  const { id, giveAway } = passing();
  await world.app.open(page, `#/tasks?sel=${id}`);
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Goes away' })).toBeVisible();
  const panel = inspector(page);
  const field = panel.getByLabel('Add an annotation');
  await field.fill('meant for the first one');

  giveAway();
  await page.evaluate(() => (location.hash = '#/tasks?sel=1'));
  await expect(panel.getByRole('heading', { level: 2, name: 'First task' })).toBeVisible();
  await page.evaluate((sel) => (location.hash = `#/tasks?sel=${sel}`), id);
  await expect(panel.getByRole('heading', { level: 2, name: 'Has its number now' })).toBeVisible();
  // The text is there to copy, under the task it was typed for, and not in this one's field.
  await expect(panel.getByText(`This was an annotation for #${id} “Goes away”, which is gone.`)).toBeVisible();
  await expect(panel.getByText('meant for the first one')).toBeVisible();
  await expect(field).toHaveValue('');
  await field.fill('for the second');
  await field.press('Enter');
  await expect(field).toHaveValue('');
  await expect(panel.getByRole('region', { name: 'Annotations' }).getByText('for the second')).toBeVisible();
  expect(bodies(id)).toEqual(['for the second']);
});

test('an annotation and a dependency on their way to a number do not land on the task that takes it', async ({ page }) => {
  const id = await opened(page, 'Has something to give');
  world.app.cli('annotate', id, 'for one task only');
  const panel = inspector(page);
  const send = async (method: string, press: () => Promise<void>) => {
    const target = passing();
    await press();
    await page.keyboard.type(`#${target.id}`);
    await expect(panel.getByRole('button', { name: `#${target.id} Goes away` })).toBeVisible();
    const calls = await hold(page, method);
    await page.keyboard.press('Enter');
    await expect.poll(() => calls.count).toBe(1);
    target.giveAway();
    calls.release();
    await expect(panel.getByRole('alert').filter({ hasText: 'not_found' })).toBeVisible();
    return target.id;
  };
  const moved = await send('annotation.move', () => panel.getByRole('button', { name: 'Move annotation: for one task only', exact: true }).click());
  expect(bodies(moved)).toEqual([]);
  expect(bodies(id)).toEqual(['for one task only']);
  await page.keyboard.press('Escape');

  await send('dependency.add', () => panel.getByRole('button', { name: 'Add a blocker or link' }).click());
  expect(world.app.json<{ depends_on: number[] }>('show', id).depends_on).toEqual([]);
});

test('what is typed while a save is on its way is still there after it, and saves on top', async ({ page }) => {
  const id = await opened(page, 'As it was');
  const panel = inspector(page);
  await panel.getByRole('button', { name: 'Edit', exact: true }).click();
  const field = panel.getByLabel('Title', { exact: true });
  await field.fill('First title');
  const calls = await hold(page, 'task.modify');
  await field.press('Enter');
  await expect.poll(() => calls.count).toBe(1);
  await field.fill('Second title');
  calls.release();
  await expect.poll(() => show(id).title).toBe('First title');
  await expect(panel.getByRole('button', { name: 'Save' })).not.toHaveAttribute('aria-busy', 'true');
  await expect(field).toHaveValue('Second title');
  await field.press('Enter');
  await expect(panel.getByRole('heading', { level: 2, name: 'Second title' })).toBeVisible();
  expect(show(id).title).toBe('Second title');
});

test('an annotation that changes while its removal is on the way is not erased, and is asked about again', async ({ page }) => {
  const id = await opened(page, 'Races the terminal');
  world.app.cli('annotate', id, 'as it was read');
  const panel = inspector(page);
  await panel.getByRole('button', { name: 'Remove annotation: as it was read' }).click();
  const calls = await hold(page, 'annotation.remove');
  await panel.getByRole('button', { name: 'Remove annotation', exact: true }).click();
  await expect.poll(() => calls.count).toBe(1);
  world.app.cli('annotate', id, '--edit', '1', 'rewritten in the terminal');
  calls.release();

  const ask = panel.getByRole('group', { name: /^Remove annotation/ });
  await expect(ask).toContainText('It changed while you were reading');
  await expect(ask).toContainText('rewritten in the terminal');
  expect(bodies(id)).toEqual(['rewritten in the terminal']);

  await ask.getByRole('button', { name: 'I have read it' }).click();
  await ask.getByRole('button', { name: 'Remove annotation' }).click();
  await expect(panel.getByText('Removed the annotation.')).toBeVisible();
  expect(bodies(id)).toEqual([]);
});

test('an annotation still on its way is not sent twice by closing and reopening the pane', async ({ page }) => {
  const id = await opened(page, 'Sent once');
  const panel = inspector(page);
  const calls = await hold(page, 'annotation.add');
  await panel.getByLabel('Add an annotation').fill('only once');
  await page.keyboard.press('Enter');
  await expect.poll(() => calls.count).toBe(1);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await page.keyboard.press('i');
  const field = panel.getByLabel('Add an annotation');
  await expect(field).toHaveValue('only once');
  await field.press('Enter');
  calls.release();
  await expect(field).toHaveValue('');
  await expect(panel.getByText('only once')).toBeVisible();
  expect(calls.count).toBe(1);
  expect(bodies(id)).toEqual(['only once']);
});

for (const size of [
  { width: 1024, height: 700 },
  { width: 640, height: 480 },
]) {
  test(`with text at 200% at ${size.width}x${size.height} the pane says which task it is, and the safe answer is in reach`, async ({ page }) => {
    await page.setViewportSize(size);
    await world.app.open(page, '#/tasks?sel=2');
    await page.keyboard.press('i');
    const panel = inspector(page);
    await expect(panel.getByRole('heading', { level: 2 })).toBeVisible();
    await doubleText(page);

    const inside = async (name: string) => {
      const button = (await panel.getByRole('button', { name, exact: true }).boundingBox())!;
      const pane = (await panel.boundingBox())!;
      const close = (await panel.getByRole('button', { name: 'Close pane' }).boundingBox())!;
      expect(button.y).toBeGreaterThan(close.y + close.height);
      expect(button.y + button.height).toBeLessThanOrEqual(pane.y + pane.height + 1);
      expect(button.x + button.width).toBeLessThanOrEqual(pane.x + pane.width);
    };
    await panel.getByRole('button', { name: 'More actions for #2' }).click();
    await panel.getByRole('menuitem', { name: 'Cancel task…' }).click();
    await expect(panel.getByRole('button', { name: 'Keep it open' })).toBeFocused();
    await inside('Keep it open');
    await page.keyboard.press('Escape');

    await panel.getByRole('button', { name: 'Remove annotation: one finding' }).click();
    await inside('Keep');
    // Scrolled this far down, the head is gone and the row above still names the task.
    await expect(panel.getByRole('heading', { level: 2 })).not.toBeInViewport();
    await expect(panel.getByText('#2', { exact: true }).first()).toBeInViewport();
    await expect(panel.getByRole('button', { name: 'Close pane' })).toBeInViewport();
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBe(0);
  });
}

test('a tag without a break in it leaves its × in the pane at 200% text, and a finger can hit it', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 640, height: 480 }, hasTouch: true, isMobile: true });
  const page = await context.newPage();
  const tag = 'a-tag-that-goes-on-and-on-without-a-single-place-to-break-it-anywhere';
  const id = world.app.json<{ short_id: number }>('add', 'Has a long tag').short_id;
  world.app.cli('tag', String(id), `+${tag}`);
  await world.app.open(page, `#/tasks?sel=${id}`);
  const panel = inspector(page);
  await page.keyboard.press('i');
  await expect(panel.getByRole('heading', { level: 2, name: 'Has a long tag' })).toBeVisible();
  await doubleText(page);

  const remove = panel.getByRole('button', { name: `Remove tag +${tag}` });
  await remove.scrollIntoViewIfNeeded();
  const pane = (await panel.boundingBox())!;
  const box = (await remove.boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(pane.x + pane.width);
  expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(32);
  // Beside its label the tag would be a sliver: it has the pane's width under it.
  const label = (await panel.getByText('Tags', { exact: true }).boundingBox())!;
  const name = (await panel.getByText(`+${tag}`, { exact: true }).boundingBox())!;
  expect(name.y).toBeGreaterThanOrEqual(label.y + label.height);
  expect(name.width).toBeGreaterThan(pane.width / 2);
  await remove.tap();
  await expect(panel.getByRole('button', { name: 'Keep', exact: true })).toBeInViewport();
  await context.close();
});

test('the first text of an annotation, typed again while a save is out, is the next edit of it', async ({ page }) => {
  const id = await opened(page, 'Has a note to edit');
  world.app.cli('annotate', id, 'Original body');
  const panel = inspector(page);
  await panel.getByRole('button', { name: 'Edit annotation: Original body' }).click();
  const field = panel.getByRole('textbox', { name: 'Annotation', exact: true });
  const save = panel.getByRole('button', { name: 'Save', exact: true });
  await field.fill('Sent body');
  const update = await hold(page, 'annotation.update');
  await save.click();
  await expect.poll(() => update.count).toBe(1);
  await field.fill('Original body');
  update.release();
  await expect(save).not.toHaveAttribute('aria-busy', 'true');
  await expect(field).toHaveValue('Original body');
  expect(bodies(id)).toEqual(['Sent body']);
  await save.click();
  await expect(field).toHaveCount(0);
  expect(bodies(id)).toEqual(['Original body']);
});

test('an Enter held down through the lookup of a number confirms nothing', async ({ page }) => {
  await opened(page, 'Gets no blocker by accident');
  const panel = inspector(page);
  const lookup = await hold(page, 'task.get');
  const add = await hold(page, 'dependency.add');
  add.release();
  await panel.getByRole('button', { name: 'Add a blocker or link' }).click();
  await panel.getByRole('textbox', { name: 'Task', exact: true }).fill('#1');
  await page.keyboard.down('Enter');
  await expect.poll(() => lookup.count).toBeGreaterThan(0);
  lookup.release();
  const match = panel.getByRole('button', { name: '#1 First task' });
  await expect(match).toBeFocused();
  for (let repeat = 0; repeat < 3; repeat++) await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  await expect(match).toBeFocused();
  expect(add.count).toBe(0);
  await page.keyboard.press('Enter');
  await expect.poll(() => add.count).toBe(1);
});

test('Done on a task that someone claimed meanwhile says who has it, and not what to type in a terminal', async ({ page }) => {
  const id = await opened(page, 'Claimed under the reader');
  const done = await hold(page, 'task.done');
  await inspector(page).getByRole('button', { name: 'Done' }).click();
  await expect.poll(() => done.count).toBe(1);
  world.app.cli('claim', id, '--holder', 'builder-2');
  done.release();
  await expect(inspector(page).getByRole('alert')).toHaveText('Not marked done: builder-2 has claimed it.');
  expect(world.app.json<{ status: string }>('show', id).status).toBe('pending');
});
