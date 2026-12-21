import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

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

/** Make a task through the New task form; it opens in the inspector. */
async function create(page: Page, title: string, fields: { project?: string; priority?: string } = {}): Promise<void> {
  await page.getByRole('button', { name: 'New task' }).click();
  const form = page.getByRole('form', { name: 'New task' });
  await form.getByLabel('Title').fill(title);
  if (fields.project !== undefined) await form.getByLabel('Project').selectOption(fields.project);
  if (fields.priority !== undefined) await form.getByLabel('Priority').selectOption(fields.priority);
  await form.getByRole('button', { name: 'Create' }).click();
  await expect(form).toBeHidden();
  await expect(inspector(page).getByRole('heading', { level: 2, name: title })).toBeVisible();
}

/** The short id the inspector shows, e.g. 58. */
async function shownId(page: Page): Promise<string> {
  const text = await inspector(page).getByText(/^#\d+$/).first().textContent();
  return (text ?? '').replace('#', '');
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
  await expect(form.getByRole('alert')).toContainText('Changed elsewhere since you started editing');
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

test('a note, a check and a blocker are added from the inspector', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Gains things');
  const id = await shownId(page);
  const panel = inspector(page);

  const composer = panel.getByRole('textbox', { name: `Add an annotation to #${id}` });
  await composer.fill('First finding');
  await composer.press('Enter');
  await expect(panel.getByRole('heading', { name: 'Annotations 1' })).toBeVisible();
  await expect(panel.getByText('First finding')).toBeVisible();

  await panel.getByRole('button', { name: 'Add a check' }).click();
  await panel.getByLabel('New check').fill('the suite is green');
  await panel.getByLabel('New check').press('Enter');
  const check = panel.getByRole('button', { name: 'Mark passed: the suite is green' });
  await expect(check).toBeVisible();
  await check.click();
  await expect(panel.getByRole('button', { name: 'Reopen check: the suite is green' })).toBeVisible();

  await panel.getByRole('button', { name: 'Add a blocker or link' }).click();
  await panel.getByLabel('Task', { exact: true }).fill('#1');
  await expect(panel.getByRole('list', { name: 'Matches' }).getByRole('button', { name: '#1 Alpha task' })).toBeVisible();
  await panel.getByLabel('Task', { exact: true }).press('Enter');
  await expect(panel.getByRole('region', { name: 'Linked' }).getByRole('button', { name: '#1 Alpha task blocked by' })).toBeVisible();

  const stored = world.app.json<{
    annotations: { body: string }[];
    checks: { body: string; state: string }[];
    depends_on: string[];
  }>('show', id);
  expect(stored.annotations.map((note) => note.body)).toEqual(['First finding']);
  expect(stored.checks).toMatchObject([{ body: 'the suite is green', state: 'passed' }]);
  expect(stored.depends_on).toHaveLength(1);
});

test('a tag is added and removed from the inspector (#107)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Wears tags');
  const id = await shownId(page);
  const panel = inspector(page);
  const tags = () => world.app.json<{ tags: string[] }>('show', id).tags;

  await panel.getByRole('button', { name: 'Add a tag' }).click();
  await panel.getByLabel('New tag').fill('+launch mobile');
  await panel.getByLabel('New tag').press('Enter');
  await expect(panel.getByRole('button', { name: 'Remove tag +mobile' })).toBeVisible();
  expect(tags().sort()).toEqual(['launch', 'mobile']);

  await panel.getByRole('button', { name: 'Remove tag +launch' }).click();
  const ask = panel.getByRole('group', { name: 'Remove tag +launch' });
  await expect(ask).toContainText(`Remove +launch from #${id}?`);
  await ask.getByRole('button', { name: 'Remove tag' }).click();
  await expect(panel.getByText('Removed +launch.')).toBeVisible();
  expect(tags()).toEqual(['mobile']);
});

test('a blocker link opens the blocking task', async ({ page }) => {
  const id = world.app.json<{ short_id: number }>('add', 'Blocked by alpha').short_id;
  world.app.cli('dep', String(id), '1');
  await world.app.open(page, `#/tasks?sel=${id}`);
  await page.keyboard.press('i');
  await inspector(page).getByRole('region', { name: 'Linked' }).getByRole('button', { name: /^#1 Alpha task/ }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Alpha task' })).toBeVisible();
  await expect(page).toHaveURL(/sel=1(&|$)/);
});

test('an annotation the CLI writes shows up in the open inspector', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=2');
  await page.keyboard.press('i');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Beta task' })).toBeVisible();
  world.app.cli('annotate', '2', 'written from the terminal');
  await expect(inspector(page).getByText('written from the terminal')).toBeVisible();
});

test('an annotation is edited, moved to another task and removed from the inspector (#112)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Holds notes');
  const id = await shownId(page);
  world.app.cli('annotate', id, 'first finding');
  world.app.cli('annotate', id, 'belongs elsewhere');
  const panel = inspector(page);
  const bodies = (ref: string) => world.app.json<{ annotations: { body: string }[] }>('show', ref).annotations.map((note) => note.body);

  await panel.getByRole('button', { name: 'Edit annotation: first finding' }).click();
  const form = panel.getByRole('form', { name: 'Edit annotation: first finding' });
  await expect(form.getByLabel('Annotation', { exact: true })).toBeFocused();
  await form.getByLabel('Annotation', { exact: true }).fill('first finding, corrected');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(form).toHaveCount(0);
  await expect(panel.getByText('first finding, corrected')).toBeVisible();
  expect(bodies(id)).toEqual(['first finding, corrected', 'belongs elsewhere']);

  await panel.getByRole('button', { name: 'Move annotation: belongs elsewhere', exact: true }).click();
  await panel.getByLabel('Move to task').fill('#2');
  await expect(panel.getByRole('list', { name: 'Matches' }).getByRole('button', { name: /^#2 / })).toBeVisible();
  await panel.getByLabel('Move to task').press('Enter');
  await expect(panel.getByText(/^Moved to #2 /)).toBeVisible();
  expect(bodies(id)).toEqual(['first finding, corrected']);
  expect(bodies('2')).toContain('belongs elsewhere');

  await panel.getByRole('button', { name: 'Remove annotation: first finding, corrected' }).click();
  const ask = panel.getByRole('group', { name: /Remove annotation/ });
  await expect(ask).toContainText('first finding, corrected');
  await expect(ask).toContainText('erased for good');
  await ask.getByRole('button', { name: 'Remove annotation' }).click();
  await expect(panel.getByText('Removed the annotation.')).toBeVisible();
  expect(bodies(id)).toEqual([]);
});

test('an annotation changed in the terminal while it is edited is shown, not written over (#112)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Contested note');
  const id = await shownId(page);
  world.app.cli('annotate', id, 'as it was');
  const panel = inspector(page);
  await panel.getByRole('button', { name: 'Edit annotation: as it was' }).click();
  await panel.getByLabel('Annotation', { exact: true }).fill('mine');
  world.app.cli('annotate', id, '--edit', '1', 'theirs');
  await expect(panel.getByRole('alert')).toContainText('theirs');
  await expect(panel.getByLabel('Annotation', { exact: true })).toHaveValue('mine');
  await panel.getByRole('button', { name: 'Save mine over it' }).click();
  await expect(panel.getByRole('form', { name: /^Edit annotation/ })).toHaveCount(0);
  await expect(panel.getByText('mine', { exact: true })).toBeVisible();
  expect(world.app.json<{ annotations: { body: string }[] }>('show', id).annotations.map((each) => each.body)).toEqual(['mine']);
});

test('a check is failed and passed with evidence, and removed, from the inspector (#113)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Has checks to mark');
  const id = await shownId(page);
  world.app.cli('check', 'add', id, 'the grid renders');
  const panel = inspector(page);
  const stored = () =>
    world.app.json<{ checks: { body: string; state: string; evidence: string | null }[] }>('show', id).checks.map(({ state, evidence }) => [state, evidence]);

  await panel.getByRole('button', { name: 'Mark with evidence: the grid renders' }).click();
  await expect(panel.getByLabel('Evidence', { exact: true })).toBeFocused();
  await page.keyboard.type('blank at 640px');
  await panel.getByRole('button', { name: 'Failed', exact: true }).click();
  // The row's own mark: the evidence's words are also in the field they were typed in.
  await expect(panel.getByText('failed', { exact: true })).toBeVisible();
  await expect(panel.getByText('blank at 640px')).toBeVisible();
  expect(stored()).toEqual([['failed', 'blank at 640px']]);

  await panel.getByRole('button', { name: 'Mark passed…: the grid renders' }).click();
  await page.keyboard.type('renders at 640px');
  await panel.getByRole('button', { name: 'Passed', exact: true }).click();
  await expect(panel.getByRole('button', { name: 'Reopen check: the grid renders' })).toBeVisible();
  expect(stored()).toEqual([['passed', 'renders at 640px']]);

  await panel.getByRole('button', { name: 'Remove check: the grid renders' }).click();
  await expect(panel.getByRole('group', { name: 'Remove check: the grid renders' })).toContainText('renders at 640px');
  await panel.getByRole('button', { name: 'Remove check', exact: true }).click();
  await expect(panel.getByText('Removed the check.')).toBeVisible();
  expect(stored()).toEqual([]);
});

test('a blocker is removed from either end, and only that one (#114)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'In the middle');
  const id = await shownId(page);
  world.app.cli('dep', id, '1');
  world.app.cli('dep', id, '2');
  world.app.cli('add', 'Waits for the middle', 'project:beta');
  const last = String(world.app.json<{ tasks: { short_id: number }[] }>('list', 'title:"Waits for the middle"').tasks[0]!.short_id);
  world.app.cli('dep', last, id);
  const linked = inspector(page).getByRole('region', { name: 'Linked' });
  const blockers = (ref: string) => world.app.json<{ depends_on: string[] }>('show', ref).depends_on.length;

  await linked.getByRole('button', { name: /^Remove dependency: blocked by #1 / }).click();
  await expect(linked.getByRole('group')).toContainText(`#${id} blocked by #1 Alpha task`);
  await linked.getByRole('button', { name: 'Remove dependency', exact: true }).click();
  await expect(linked.getByText('Removed the dependency.')).toBeVisible();
  await expect(linked.getByRole('button', { name: /^#1 / })).toHaveCount(0);
  await expect(linked.getByRole('button', { name: /^#2 / })).toBeVisible();
  expect(blockers(id)).toBe(1);

  await linked.getByRole('button', { name: `Remove dependency: blocks #${last} Waits for the middle` }).click();
  await linked.getByRole('button', { name: 'Remove dependency', exact: true }).click();
  await expect(linked.getByRole('button', { name: /Waits for the middle/ })).toHaveCount(0);
  expect(blockers(last)).toBe(0);
  expect(blockers(id)).toBe(1);
});

test('a link to a document found by its words is added and removed (#114)', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Follows a ruling');
  world.app.cli('memory', 'add', 'Zebra ruling', 'stripes run downward');
  const linked = inspector(page).getByRole('region', { name: 'Linked' });
  const links = () => world.app.json<{ links: { relation: string }[] }>('export').links.map((link) => link.relation);

  await linked.getByRole('button', { name: 'Add a blocker or link' }).click();
  await linked.getByRole('combobox').selectOption('implements');
  const target = linked.getByLabel('Task, document or project');
  await target.fill('zebra');
  await expect(linked.getByRole('list', { name: 'Matches' }).getByRole('button', { name: 'Zebra ruling' })).toBeVisible();
  await target.press('Enter');
  await page.keyboard.press('Enter');
  await expect(linked.getByRole('button', { name: 'Zebra ruling implements', exact: true })).toBeVisible();
  await expect(target).toBeFocused();
  expect(links()).toEqual(['implements_decision']);

  await linked.getByRole('button', { name: 'Remove link: implements Zebra ruling' }).click();
  await linked.getByRole('button', { name: 'Remove link', exact: true }).click();
  await expect(linked.getByText('Removed the link.')).toBeVisible();
  await expect(linked.getByRole('button', { name: 'Zebra ruling implements', exact: true })).toHaveCount(0);
  expect(links()).toEqual([]);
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
