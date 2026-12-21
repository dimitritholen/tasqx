import { create, expect, inspector, scratchApp, shownId, test } from './harness';

/** What the task pane adds to a task, changes on it and takes off: annotations, checks, tags, dependencies, links. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('init', 'beta');
  seed.cli('add', 'Alpha task', 'project:alpha'); // #1
  seed.cli('add', 'Beta task', 'project:beta'); // #2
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
