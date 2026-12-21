import type { Dialog, Locator, Page } from '@playwright/test';

import { create, expect, hold, inspector, scratchApp, test } from './harness';

/** The browser build asks before its tab goes with text in it, or with a write out (task 209). */

const world = scratchApp((seed) => seed.cli('add', 'Ship the pricing page'));

/** Close the tab as a person does, and answer what the browser asks; `asked` says whether it did. */
async function leave(page: Page, answer: 'stay' | 'go'): Promise<boolean> {
  let asked = false;
  const onDialog = async (dialog: Dialog): Promise<void> => {
    asked = dialog.type() === 'beforeunload';
    await (answer === 'stay' ? dialog.dismiss() : dialog.accept());
  };
  page.on('dialog', onDialog);
  await page.close({ runBeforeUnload: true });
  if (answer === 'stay') await expect.poll(() => asked).toBe(true);
  else await expect.poll(() => page.isClosed()).toBe(true);
  if (!page.isClosed()) page.off('dialog', onDialog);
  return asked;
}

async function openTask(page: Page): Promise<void> {
  await world.app.open(page, '#/tasks?sel=1');
  await page.keyboard.press('i');
  await expect(inspector(page).getByLabel('Add an annotation')).toBeVisible();
}

async function noteField(page: Page): Promise<Locator> {
  await world.app.open(page, '#/notes');
  return page.getByLabel('Capture');
}

async function titleField(page: Page): Promise<Locator> {
  await world.app.open(page, '#/tasks');
  await page.getByRole('button', { name: 'New task' }).click();
  return page.getByRole('form', { name: 'New task' }).getByLabel('Title');
}

/** The notes or the tasks the store has now, by their text. */
function stored(what: 'note' | 'task'): string[] {
  if (what === 'note') return world.app.json<{ notes: { body: string }[] }>('notes').notes.map(({ body }) => body);
  return world.app.json<{ tasks: { title: string }[] }>('export').tasks.map(({ title }) => title);
}

test('the tab closes at once with nothing typed, also after something was saved', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await create(page, 'Call the bank');
  await page.mouse.click(5, 5);
  expect(await leave(page, 'go')).toBe(false);
});

test('unsaved text is asked about, and staying keeps the text, the caret and the focus', async ({ page }) => {
  await openTask(page);
  const field = inspector(page).getByLabel('Add an annotation');
  await field.fill('my words');
  await page.keyboard.press('ArrowLeft');
  expect(await leave(page, 'stay')).toBe(true);
  await expect(field).toBeFocused();
  await page.keyboard.type('!');
  await expect(field).toHaveValue('my word!s');
  expect(await leave(page, 'go')).toBe(true);
});

test('a new task and a note that are only half typed are asked about', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await page.getByRole('button', { name: 'New task' }).click();
  await page.getByRole('form', { name: 'New task' }).getByLabel('Title').fill('Half a thought');
  expect(await leave(page, 'stay')).toBe(true);
  await page.getByRole('button', { name: 'Cancel' }).click();
  await page.goto(`${world.app.url}#/notes`);
  await page.getByPlaceholder(/^An idea/).fill('read this');
  expect(await leave(page, 'go')).toBe(true);
});

test('a write that has no answer yet is asked about, and not once it has landed', async ({ page }) => {
  await openTask(page);
  const write = await hold(page, 'annotation.add');
  const field = inspector(page).getByLabel('Add an annotation');
  await field.fill('on its way');
  await field.press('Enter');
  await expect.poll(() => write.count).toBe(1);
  expect(await leave(page, 'stay')).toBe(true);
  write.release();
  await expect(field).toHaveValue('');
  expect(await leave(page, 'go')).toBe(false);
});

for (const [what, start, method] of [
  ['note', noteField, 'note.add'],
  ['task', titleField, 'task.add'],
] as const)
  test(`what is typed after a new ${what} was sent stays, and is asked about`, async ({ page }) => {
    const field = await start(page);
    const write = await hold(page, method);
    await field.fill('sent');
    await field.press('Enter');
    await expect.poll(() => write.count).toBe(1);
    await field.pressSequentially(' and more');
    const answered = page.waitForResponse((response) => (response.request().postData() ?? '').includes(`"method":"${method}"`));
    write.release();
    await answered;
    await expect.poll(() => stored(what)).toContain('sent');
    await expect(field).toHaveValue('sent and more');
    expect(await leave(page, 'go')).toBe(true);
  });

test('a note archived without an answer is asked about until it is checked, on any screen', async ({ page }) => {
  world.app.cli('note', 'Maybe archived');
  await world.app.open(page, '#/notes');
  await page.getByRole('grid', { name: 'Notes' }).getByText('Maybe archived').click();
  await page.route((url) => url.pathname === '/__tasqx/send', (route) =>
    (route.request().postData() ?? '').includes('"method":"note.update"') ? route.fulfill({ status: 502 }) : route.fallback());
  await inspector(page).getByRole('button', { name: 'Archive' }).click();
  const checked = page.getByRole('button', { name: /^I have checked a change to note/ });
  await expect(checked).toBeVisible();
  await page.goto(`${world.app.url}#/reports`);
  expect(await leave(page, 'stay')).toBe(true);
  await checked.click();
  expect(await leave(page, 'go')).toBe(false);
});
