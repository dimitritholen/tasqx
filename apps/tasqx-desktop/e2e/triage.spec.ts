import type { Page } from '@playwright/test';

import { expect, hold, inspector, scratchApp, test } from './harness';
import type { ScratchApp } from './harness';

/** The triage inbox (#110) on a real daemon: what agents filed, decided on by a person. */

const world = scratchApp((seed) => seed.cli('add', 'Add a dark theme'));

interface Task {
  id: string;
  short_id: number;
  status: string;
  annotations: { body: string }[];
}

const propose = (app: ScratchApp, title: string, ...more: string[]): string =>
  String(app.json<{ short_id: number }>('add', title, '--triage', ...more).short_id);
const task = (app: ScratchApp, id: string): Task => app.json<Task>('show', id);

/** An agent files one over MCP, which names the tool. */
function proposeOverMcp(app: ScratchApp, title: string): void {
  const messages = [
    { id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'claude-code', version: '1' } } },
    { method: 'notifications/initialized' },
    { id: 2, method: 'tools/call', params: { name: 'tasqx_add_task', arguments: { title, status: 'triage', discovered_from: 1 } } },
  ];
  const input = messages.map((message) => `${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`).join('');
  app.daemon.cli(['mcp', 'serve', '--scope', 'write'], { input });
}

const proposals = (page: Page) => page.getByRole('grid', { name: 'Proposals' });
const row = (page: Page, title: string) => proposals(page).getByRole('row').filter({ hasText: title });
const shows = (page: Page, title: string) => expect(inspector(page).getByRole('heading', { level: 2, name: title })).toBeVisible();
const said = (page: Page, text: string) => expect(page.getByRole('main').getByRole('status').filter({ hasText: text })).toBeVisible();

/** What an earlier test left is not this one's. */
test.beforeEach(() => {
  for (const { short_id } of world.app.json<{ tasks: { short_id: number }[] }>('triage').tasks) world.app.cli('decline', String(short_id));
});

test('one proposal is accepted, one declined with a reason and one marked a duplicate, by keyboard', async ({ page }) => {
  proposeOverMcp(world.app, 'Cache the tokens');
  const filed = world.app.json<{ tasks: { short_id: number }[] }>('triage').tasks[0]!;
  const [accepted, declined] = [String(filed.short_id), propose(world.app, 'Rewrite it in C')];
  const [repeated, last] = [propose(world.app, 'Dark mode please'), propose(world.app, 'Rename the flag')];
  world.app.cli('annotate', repeated, 'Asked for on the forum');
  await world.app.open(page, '#/triage');
  await expect(proposals(page).getByRole('row')).toHaveCount(5);
  await expect(proposals(page).getByRole('row').nth(1)).toContainText('Cache the tokens');
  await expect(row(page, 'Cache the tokens')).toContainText('claude-code');
  await expect(row(page, 'Cache the tokens').getByRole('link')).toHaveText('#1 Add a dark theme');

  await page.keyboard.press('j');
  await page.keyboard.press('Enter');
  await shows(page, 'Cache the tokens');
  await page.keyboard.press('y');
  await said(page, `Accepted #${accepted}.`);
  await shows(page, 'Rewrite it in C');
  await expect(row(page, 'Rewrite it in C')).toBeFocused();

  await page.keyboard.press('x');
  await page.keyboard.type('We stay with Rust');
  await page.keyboard.press('Enter');
  await said(page, `Declined #${declined}.`);
  await shows(page, 'Dark mode please');
  await expect(row(page, 'Dark mode please')).toBeFocused();

  await page.keyboard.press('u');
  await page.keyboard.type('dark theme');
  await expect(inspector(page).getByRole('list', { name: 'Matches' }).getByRole('button')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(inspector(page).getByRole('button', { name: /#1 Add a dark theme/ })).toBeFocused();
  await page.keyboard.press('Enter');
  await said(page, `Marked #${repeated} a duplicate of #1.`);
  await shows(page, 'Rename the flag');
  await expect(row(page, 'Rename the flag')).toBeFocused();

  expect(task(world.app, accepted).status).toBe('pending');
  expect(task(world.app, declined).status).toBe('cancelled');
  expect(task(world.app, declined).annotations.map(({ body }) => body).join()).toContain('We stay with Rust');
  expect(task(world.app, repeated).status).toBe('cancelled');
  expect(task(world.app, '1').annotations.map(({ body }) => body).join()).toContain('Asked for on the forum');
  expect(task(world.app, last).status).toBe('triage');
});

test('the last decision leaves the explanation of what lands here', async ({ page }) => {
  propose(world.app, 'The only one');
  await world.app.open(page, '#/triage');
  await row(page, 'The only one').click();
  await shows(page, 'The only one');
  await page.keyboard.press('y');
  await expect(page.getByText('No proposals to decide on')).toBeVisible();
  await expect(page.locator('#main-content')).toBeFocused();
});

test('a proposal that was handled in a terminal says so, and the next one is a press away', async ({ page }) => {
  const [first] = [propose(world.app, 'Taken elsewhere'), propose(world.app, 'Still open')];
  await world.app.open(page, '#/triage');
  await row(page, 'Taken elsewhere').click();
  await shows(page, 'Taken elsewhere');
  world.app.cli('decline', first);
  await expect(inspector(page).getByText(`#${first} was declined already, and is cancelled now.`)).toBeVisible();
  await expect(row(page, 'Taken elsewhere')).toHaveCount(0);
  await inspector(page).getByRole('button', { name: 'Next proposal' }).click();
  await shows(page, 'Still open');
});

test('an annotation edited while an acceptance is on its way refuses it, and the next press is about the new text', async ({ page }) => {
  const id = propose(world.app, 'Read before you accept');
  world.app.cli('annotate', id, 'Proceed as intended');
  await world.app.open(page, '#/triage');
  await row(page, 'Read before you accept').click();
  await expect(inspector(page).getByText('Proceed as intended')).toBeVisible();
  const held = await hold(page, 'task.triage');
  await page.keyboard.press('y');
  await expect.poll(() => held.count).toBe(1);
  world.app.cli('annotate', id, '--edit', '1', 'Stop, decision changed');
  held.release();
  await expect(inspector(page).getByText(/It changed while you were reading, so nothing was decided/)).toBeVisible();
  await expect(inspector(page).getByText('Stop, decision changed')).toBeVisible();
  expect(held.count).toBe(1);
  expect(task(world.app, id).status).toBe('triage');
  await page.keyboard.press('y');
  await said(page, `Accepted #${id}.`);
});

test('at 800x600 ten proposals go by with one key each, and nothing is cut sideways', async ({ page }) => {
  const titles = Array.from({ length: 10 }, (_, at) => `Proposal number ${at + 1} with a title that is long enough to need its room`);
  for (const title of titles) propose(world.app, title);
  await page.setViewportSize({ width: 800, height: 600 });
  await world.app.open(page, '#/triage');
  await expect(proposals(page)).toBeVisible();
  await page.keyboard.press('j');
  for (const title of titles) {
    await expect(row(page, title)).toBeFocused();
    await expect(row(page, title)).toHaveAttribute('data-task-id', /.+/);
    await page.keyboard.press('y');
  }
  await expect(page.getByText('No proposals to decide on')).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('in a small window a row takes one line for what nobody said, and starts its second line at the left', async ({ page }) => {
  proposeOverMcp(world.app, 'Tool and task');
  propose(world.app, 'Task alone', '--discovered-from', '1');
  propose(world.app, 'Neither of them');
  await page.setViewportSize({ width: 800, height: 600 });
  await world.app.open(page, '#/triage');
  const box = async (title: string, part: 'title' | 'link') =>
    (await (part === 'link' ? row(page, title).getByRole('link') : row(page, title).getByText(title)).boundingBox())!;
  expect((await box('Task alone', 'link')).x).toBeCloseTo((await box('Task alone', 'title')).x, 0);
  const tool = (await row(page, 'Tool and task').getByText('claude-code').boundingBox())!;
  const gap = (await box('Tool and task', 'link')).x - (tool.x + tool.width);
  expect(gap).toBeGreaterThanOrEqual(4);
  expect(gap).toBeLessThanOrEqual(16);
  const height = async (title: string) => (await row(page, title).boundingBox())!.height;
  expect(await height('Neither of them')).toBeLessThan(await height('Task alone'));
  await expect(row(page, 'Neither of them').getByRole('gridcell')).toHaveCount(5);
});

test('a key held down to open the field of a decision types nothing in it', async ({ page }) => {
  propose(world.app, 'Hold the key');
  await world.app.open(page, '#/triage');
  await row(page, 'Hold the key').click();
  await shows(page, 'Hold the key');
  for (const [key, name] of [['x', 'Why not (optional)'], ['u', 'The task it repeats']] as const) {
    const field = inspector(page).getByRole('textbox', { name });
    await row(page, 'Hold the key').focus();
    for (let press = 0; press < 4; press += 1) await page.keyboard.down(key);
    await page.keyboard.up(key);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('');
    await page.keyboard.type('xu');
    await expect(field).toHaveValue('xu');
  }
});

test('the arrow keys go through every saved view of the picker on Tasks, and Triage there points to the inbox', async ({ page }) => {
  // On a Mac the arrows open the menu of the system, which no test reaches.
  test.skip(process.platform === 'darwin');
  propose(world.app, 'In the plain table');
  await world.app.open(page, '#/tasks');
  const picker = page.getByRole('combobox', { name: 'Saved view' });
  const link = page.getByRole('link', { name: 'triage inbox' });
  await picker.focus();
  for (const [key, views] of [
    ['ArrowDown', ['today', 'blocked', 'triage', 'done-week']],
    ['ArrowUp', ['triage', 'blocked', 'today', 'working']],
  ] as const) {
    for (const view of views) {
      await page.keyboard.press(key);
      await expect(picker).toHaveValue(view);
      await expect(picker).toBeFocused();
      await expect(page).toHaveURL(/#\/tasks/);
      await expect(link).toHaveCount(view === 'triage' ? 1 : 0);
    }
  }
  await picker.selectOption('triage');
  await expect(page.getByRole('grid', { name: 'Tasks' }).getByText('In the plain table')).toBeVisible();
  // It stays one line in a small window.
  await page.setViewportSize({ width: 800, height: 600 });
  expect((await link.locator('..').boundingBox())!.height).toBeLessThan(28);
  await link.press('Enter');
  await expect(row(page, 'In the plain table')).toBeVisible();
});
