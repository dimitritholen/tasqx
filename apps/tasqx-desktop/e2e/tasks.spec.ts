import type { Page } from '@playwright/test';

import { create, expect, inspector, test, scratchApp, shownId } from './harness';

/** The Tasks screen and the task inspector: every write a task takes from the app. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('init', 'beta');
  seed.cli('add', 'Alpha task', 'project:alpha'); // #1
  seed.cli('add', 'Beta task', 'project:beta'); // #2
  // #3 is the template; #4..#57 its copies: 55 tasks tagged +bulk, two pages.
  seed.bulk(
    ['Bulk 00', '+bulk'],
    Array.from({ length: 54 }, (_, at) => `Bulk ${String(at + 1).padStart(2, '0')}`),
  );
});

type Shown = { title: string; status: string; priority: string | null; active_since: string | null };

function grid(page: Page) {
  return page.getByRole('grid', { name: 'Tasks' });
}

function row(page: Page, title: string) {
  return grid(page).getByRole('row').filter({ hasText: title });
}

test('a new task is created, listed and opened', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Created from the app', { project: 'beta', priority: 'H' });
  const id = await shownId(page);
  await expect(row(page, 'Created from the app')).toBeVisible();
  const stored = world.app.json<Shown & { project: string }>('show', id);
  expect(stored).toMatchObject({ title: 'Created from the app', project: 'beta', priority: 'H', status: 'pending' });
});

test('the edit form saves a new title and priority', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Edit me');
  const id = await shownId(page);
  await inspector(page).getByRole('button', { name: 'Edit' }).click();
  const form = inspector(page).getByRole('form', { name: `Edit #${id}` });
  await form.getByLabel('Title').fill('Edited in the app');
  await form.getByLabel('Priority').selectOption('L');
  await form.getByLabel('Estimate').fill('2h');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Edited in the app' })).toBeVisible();
  await expect(row(page, 'Edited in the app')).toBeVisible();
  expect(world.app.json<Shown & { estimate: string }>('show', id)).toMatchObject({
    title: 'Edited in the app',
    priority: 'L',
    estimate: 'PT2H',
  });
});

test('discarding an edit leaves the task as it was', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Keep this title');
  const id = await shownId(page);
  await inspector(page).getByRole('button', { name: 'Edit' }).click();
  const form = inspector(page).getByRole('form', { name: `Edit #${id}` });
  await form.getByLabel('Title').fill('Never saved');
  await form.getByRole('button', { name: 'Discard' }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Keep this title' })).toBeVisible();
  expect(world.app.json<Shown>('show', id).title).toBe('Keep this title');
});

test('a change made elsewhere mid-edit is shown, and Retry saves over it', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Contested title');
  const id = await shownId(page);
  await inspector(page).getByRole('button', { name: 'Edit' }).click();
  const form = inspector(page).getByRole('form', { name: `Edit #${id}` });
  await form.getByLabel('Title').fill('Mine');
  world.app.cli('modify', id, 'Theirs');
  await expect(form.getByRole('alert')).toContainText('This changed while you were editing');
  const compare = form.getByRole('table', { name: 'Compare' });
  await expect(compare.getByRole('row', { name: /Title/ })).toContainText('Mine');
  await expect(compare.getByRole('row', { name: /Title/ })).toContainText('Theirs');
  await form.getByRole('button', { name: 'Retry' }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Mine' })).toBeVisible();
  expect(world.app.json<Shown>('show', id).title).toBe('Mine');
});

test('start and stop run the timer', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Time me');
  const id = await shownId(page);
  await inspector(page).getByRole('button', { name: 'Start' }).click();
  await expect(inspector(page).getByRole('button', { name: 'Stop' })).toBeVisible();
  await expect(inspector(page).getByText(/^Running 0m$/)).toBeVisible();
  expect(world.app.json<Shown>('show', id)).toMatchObject({ status: 'active', active_since: expect.any(String) });
  await inspector(page).getByRole('button', { name: 'Stop' }).click();
  await expect(inspector(page).getByRole('button', { name: 'Start' })).toBeVisible();
  expect(world.app.json<Shown>('show', id).active_since).toBeNull();
});

test('done completes a task and reopen brings it back', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Finish me');
  const id = await shownId(page);
  await inspector(page).getByRole('button', { name: 'Done' }).click();
  await expect(inspector(page).getByRole('button', { name: 'Reopen' })).toBeVisible();
  await expect(inspector(page).getByText('done', { exact: true })).toBeVisible();
  expect(world.app.json<Shown>('show', id).status).toBe('done');
  await inspector(page).getByRole('button', { name: 'Reopen' }).click();
  await expect(inspector(page).getByRole('button', { name: 'Done' })).toBeVisible();
  expect(world.app.json<Shown>('show', id).status).toBe('pending');
});

test('cancel asks first, frees what the task blocked, and reopen brings it back (#109)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Not worth doing');
  const id = await shownId(page);
  const waiting = world.app.json<{ short_id: number }>('add', 'Waits for the other').short_id;
  world.app.cli('dep', String(waiting), id);
  const panel = inspector(page);
  await expect(panel.getByRole('button', { name: `#${waiting} Waits for the other blocks` })).toBeVisible();

  // The actions stay on one line, so the menu opens inside the pane.
  const start = await panel.getByRole('button', { name: `Start #${id}` }).boundingBox();
  const more = await panel.getByRole('button', { name: `More actions for #${id}` }).boundingBox();
  expect(more!.y).toBe(start!.y);
  await panel.getByRole('button', { name: `More actions for #${id}` }).click();
  await panel.getByRole('menuitem', { name: 'Cancel task…' }).click();
  const ask = panel.getByRole('group', { name: `Cancel #${id}` });
  await expect(ask).toContainText(`Cancel #${id}?`);
  await expect(ask).toContainText('Not worth doing');
  await expect(ask).toContainText(`It stops blocking #${waiting}.`);
  await expect(ask.getByRole('button', { name: 'Keep it open' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  await expect(panel).toBeVisible();
  expect(world.app.json<Shown>('show', id).status).toBe('pending');

  await panel.getByRole('button', { name: `More actions for #${id}` }).click();
  await panel.getByRole('menuitem', { name: 'Cancel task…' }).click();
  await ask.getByRole('button', { name: 'Cancel task' }).click();
  await expect(panel.getByText(`Cancelled #${id}. No longer blocked: #${waiting}.`)).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Reopen' })).toBeFocused();
  expect(world.app.json<Shown>('show', id).status).toBe('cancelled');

  await panel.getByRole('button', { name: 'Reopen' }).click();
  await expect(panel.getByRole('button', { name: 'Done' })).toBeVisible();
  expect(world.app.json<Shown>('show', id).status).toBe('pending');
});

test('a task completed elsewhere leaves the list and its total, and stays open in the inspector', async ({ page }) => {
  world.app.cli('add', 'Leaves one', 'project:beta', '+leaving');
  world.app.cli('add', 'Leaves two', 'project:beta', '+leaving');
  const id = String(world.app.json<{ tasks: { short_id: number; title: string }[] }>('list', '+leaving').tasks.find((task) => task.title === 'Leaves two')!.short_id);
  await world.app.open(page, '#/tasks?filter=%40working%20%2Bleaving');
  await row(page, 'Leaves two').click();
  await page.keyboard.press('Enter');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Leaves two' })).toBeVisible();
  await expect(page.getByText('1–2 of 2')).toBeVisible();

  world.app.cli('done', id);
  await expect(row(page, 'Leaves two')).toHaveCount(0);
  await expect(row(page, 'Leaves one')).toBeVisible();
  await expect(page.getByText('1–1 of 1')).toBeVisible();
  await expect(inspector(page).getByRole('button', { name: 'Reopen' })).toBeVisible();
});

test('undoing a recurring completion elsewhere says the open successor is gone', async ({ page }) => {
  world.app.cli('add', 'Water the plants', 'project:beta', '+recurring', '--due', 'tomorrow', '--repeat', 'every 3 days');
  const listed = () => world.app.json<{ tasks: { short_id: number }[] }>('list', '+recurring').tasks.map((task) => task.short_id);
  const [first] = listed();
  world.app.cli('done', String(first));
  const successor = listed().find((id) => id !== first)!;
  await world.app.open(page, `#/tasks?filter=%40working%20%2Brecurring&sel=${successor}`);
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('button', { name: 'Done' })).toBeVisible();

  world.app.cli('undo');
  await expect(inspector(page).getByText(`No task #${successor}`)).toBeVisible();
  await expect(inspector(page).getByRole('button', { name: 'Done' })).toHaveCount(0);
  await expect(grid(page).locator(`[data-short-id="${first}"]`)).toBeVisible();
  await expect(grid(page).locator(`[data-short-id="${successor}"]`)).toHaveCount(0);
});

test('the filter narrows the rows, and a bad one is refused in the daemon’s words', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  const filter = page.getByLabel('Filter');
  await filter.fill('project:beta');
  await filter.press('Enter');
  await expect(page).toHaveURL(/filter=project%3Abeta/);
  await expect(row(page, 'Beta task')).toBeVisible();
  await expect(row(page, 'Alpha task')).toHaveCount(0);

  await filter.fill('due.before:');
  await filter.press('Enter');
  await expect(filter).toHaveAttribute('aria-invalid', 'true');
});

test('sorting by title orders the rows', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=%2Bbulk');
  await page.getByLabel('Sort').selectOption('title');
  await expect(grid(page).getByRole('row').nth(1)).toContainText('Bulk 00');
  await page.getByLabel('Sort').selectOption('-title');
  await expect(grid(page).getByRole('row').nth(1)).toContainText('Bulk 54');
});

test('the pager walks a 55-task result 50 rows at a time', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=%2Bbulk&sort=title');
  await expect(page.getByText('1–50 of 55')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Previous' })).toBeDisabled();
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByText('51–55 of 55')).toBeVisible();
  await expect(grid(page).getByRole('row').nth(1)).toContainText('Bulk 50');
  await expect(page.getByRole('button', { name: 'Next' })).toBeDisabled();
  await page.keyboard.press('[');
  await expect(page.getByText('1–50 of 55')).toBeVisible();
});

test('j, k and Enter drive the table from the keyboard', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=%2Bbulk&sort=title');
  await row(page, 'Bulk 00').focus();
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  await page.keyboard.press('k');
  await page.keyboard.press('Enter');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Bulk 01' })).toBeVisible();
  await expect(row(page, 'Bulk 01')).toHaveAttribute('aria-selected', 'true');
});

test('a window opened on a filtered, sorted page reads that page first (D307)', async ({ page }) => {
  // The connection opens before the screen mounts, so the first read has to
  // know the route from the address alone.
  await world.app.open(page, '#/tasks?filter=project:beta');
  await expect(row(page, 'Beta task')).toBeVisible();
  await expect(grid(page).getByRole('row').filter({ hasText: 'Alpha task' })).toHaveCount(0);
  await expect(grid(page).getByRole('row').filter({ hasText: 'Bulk' })).toHaveCount(0);

  await world.app.open(page, '#/tasks?filter=%2Bbulk&page=1');
  await expect(row(page, 'Bulk 54')).toBeVisible();
  await expect(grid(page).getByRole('row').filter({ hasText: 'Bulk 00' })).toHaveCount(0);
});

test('a filter that matches nothing closes the open pane, and a later click does not bring it back (D307)', async ({ page }) => {
  // Codex review round 1, finding 4: the pane stayed open beside "No match".
  await world.app.open(page, '#/tasks?sel=1');
  await expect(row(page, 'Alpha task')).toBeVisible();
  await page.keyboard.press('i');
  await expect(inspector(page)).toBeVisible();

  const filter = page.getByLabel('Filter');
  await filter.fill('+nosuchtag');
  await filter.press('Enter');
  await expect(page.getByText('No task matches this filter')).toBeVisible();
  await expect(inspector(page)).toBeHidden();
  await expect(page).not.toHaveURL(/sel=/);

  await filter.fill('@working');
  await filter.press('Enter');
  await row(page, 'Beta task').click();
  await expect(row(page, 'Beta task')).toHaveAttribute('aria-selected', 'true');
  await expect(inspector(page)).toBeHidden();
});

test('a link to a task outside the page still opens it in the pane (D307)', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=project:beta&sel=1');
  await expect(row(page, 'Beta task')).toBeVisible();
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Alpha task' })).toBeVisible();
});

test('n under a filter files the task there; one the filter hides is announced and opens (task #742)', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=project:beta');
  await expect(row(page, 'Beta task')).toBeVisible();
  await page.keyboard.press('n');
  await page.keyboard.type('Filed in beta');
  await page.keyboard.press('Enter');
  await expect(row(page, 'Filed in beta')).toBeVisible();
  expect(world.app.json<{ project: string }>('show', await shownId(page)).project).toBe('beta');
  await expect(page.getByText(/^Created #/)).toHaveCount(0);

  await create(page, 'Filed in alpha', { project: 'alpha' });
  const id = await shownId(page);
  await expect(page.getByText(`Created #${id} “Filed in alpha” in alpha. The current filter hides it.`)).toBeVisible();
  await row(page, 'Beta task').click();
  await page.getByRole('button', { name: `Open #${id}` }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Filed in alpha' })).toBeVisible();
});

test('n with a half-typed form open goes back to it, and the letters after it are text (task #742)', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=1');
  await page.keyboard.press('n');
  await page.keyboard.type('half');
  await row(page, 'Alpha task').click();
  await page.keyboard.press('n');
  await page.keyboard.type(' and done');
  const form = page.getByRole('form', { name: 'New task' });
  await expect(form.getByLabel('Title')).toHaveValue('half and done');
  await form.getByRole('button', { name: 'Cancel' }).focus();
  await page.keyboard.type('gd[]d');
  await expect(form).toBeVisible();
  await expect(page).toHaveURL(/#\/tasks/);
  expect(world.app.json<Shown>('show', '1').status).toBe('pending');
});
