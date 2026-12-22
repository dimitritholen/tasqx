import type { Locator, Page } from '@playwright/test';

import { expect, hold, inspector, scratchApp, test } from './harness';

/**
 * A change made through the CLI reaches each screen that is open (task 159),
 * and what the reader was doing there stays as it was. Every test makes its
 * own tasks: they share one store.
 */

const world = scratchApp((seed) => {
  for (const name of ['counted', 'burst', 'drawn', 'held', 'dragged', 'charted', 'noted', 'left']) seed.cli('init', name);
  seed.cli('add', 'Counted before', 'project:counted');
  seed.cli('add', 'Charted before', 'project:charted');
  seed.cli('memory', 'add', 'Runbook', 'How to deploy');
});

/** Add a task outside the app; its short id. */
const add = (title: string, project: string): string => String(world.app.json<{ short_id: number }>('add', title, `project:${project}`).short_id);

/** How often the page asks for `method` from now on. */
function count(page: Page, method: string): () => number {
  let seen = 0;
  page.on('request', (request) => {
    if (request.url().includes('/__tasqx/send') && (request.postData() ?? '').includes(`"method":"${method}"`)) seen += 1;
  });
  return () => seen;
}

const row = (page: Page, grid: string, text: string) => page.getByRole('grid', { name: grid }).getByRole('row').filter({ hasText: text });

test('Recent activity shows what was done elsewhere', async ({ page }) => {
  await world.app.open(page);
  const id = add('Done elsewhere', 'counted');
  await expect(page.getByRole('region', { name: 'Activity' }).getByRole('button', { name: `Open #${id}`, exact: true }).first()).toBeVisible();
  world.app.cli('done', id);
});

test('the counts on Projects change under a focus that stays', async ({ page }) => {
  await world.app.open(page, '#/projects');
  const project = page.getByRole('button', { name: /^counted\b/ });
  await expect(project).toContainText('1 open');
  await project.focus();
  add('Counted since', 'counted');
  await expect(project).toContainText('2 open');
  await expect(project).toBeFocused();
});

test('a report of twenty tasks closed at once is built a few times, and its table never goes', async ({ page }) => {
  const ids = Array.from({ length: 20 }, (_, at) => add(`Burst ${at}`, 'burst'));
  await world.app.open(page, '#/reports');
  await page.getByLabel('Group by').selectOption('status');
  const table = page.getByRole('table', { name: 'Report' });
  const pending = table.getByRole('row', { name: /^pending/ }).getByRole('cell').nth(1);
  await expect(pending).toHaveText(/^\d+$/);
  const before = Number(await pending.textContent());
  await table.evaluate((element) => element.setAttribute('data-first', ''));
  const summaries = count(page, 'report.summary');
  const lists = count(page, 'task.list');
  for (const id of ids) world.app.cli('done', id);
  await expect(pending).toHaveText(String(before - ids.length));
  await expect(page.locator('table[data-first]')).toBeVisible();
  // The report, and the shell's own summary beside it.
  expect(summaries()).toBeLessThan(20);
  expect(lists()).toBeLessThan(10);
});

test('Memory lists a new document while a search is being typed, and keeps the row that has the focus', async ({ page }) => {
  await world.app.open(page, '#/memory');
  const runbook = row(page, 'Memory search results', 'Runbook');
  await runbook.focus();
  world.app.cli('memory', 'add', 'Written by an agent', 'Deploy on Friday');
  await expect(row(page, 'Memory search results', 'Written by an agent')).toBeVisible();
  await expect(runbook).toBeFocused();
  const search = page.getByRole('textbox', { name: 'Search', exact: true });
  await search.fill('deploy');
  await expect(row(page, 'Memory search results', 'Runbook')).toBeVisible();
  world.app.cli('memory', 'add', 'A third one', 'Never deploy at night');
  await expect(row(page, 'Memory search results', 'A third one')).toBeVisible();
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('deploy');
});

test('Memory lists what an agent writes over MCP, without a refresh', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await expect(row(page, 'Memory search results', 'Runbook')).toBeVisible();
  const call = (id: number, method: string, params: object) => JSON.stringify({ jsonrpc: '2.0', id, method, params });
  const input = [
    call(1, 'initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e', version: '0' } }),
    JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }),
    call(2, 'tools/call', { name: 'tasqx_memory', arguments: { action: 'add', title: 'Ruled over MCP', body: 'Kept for later' } }),
  ];
  world.app.daemon.cli(['mcp', 'serve', '--scope', 'write'], { input: `${input.join('\n')}\n` });
  await expect(row(page, 'Memory search results', 'Ruled over MCP')).toBeVisible();
});

test('a document removed while it is being opened says that it is gone', async ({ page }) => {
  const { id } = world.app.json<{ id: string }>('memory', 'add', 'Short lived', 'Not for long');
  await world.app.open(page, '#/memory');
  const held = await hold(page, 'memory.get');
  await row(page, 'Memory search results', 'Short lived').click();
  await expect.poll(() => held.count).toBeGreaterThan(0);
  world.app.cli('memory', 'rm', id);
  await expect(row(page, 'Memory search results', 'Short lived')).toHaveCount(0);
  held.release();
  await expect(inspector(page).getByText(/is gone: it was removed elsewhere/)).toBeVisible();
  await expect(inspector(page).getByRole('button', { name: 'Remove document' })).toHaveCount(0);
});

test('an annotation that is moved while it is open says where it went', async ({ page }) => {
  const [from, to] = [add('Noted here', 'noted'), add('Noted there', 'noted')];
  world.app.cli('annotate', from, 'a wandering remark');
  await world.app.open(page, '#/memory');
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('wandering');
  await row(page, 'Memory search results', 'Noted here').click();
  await inspector(page).getByLabel('Add a note').fill('typed for the first');
  world.app.cli('annotate', from, '--move', '1', '--to', to);
  await expect(inspector(page).getByText(`This annotation was moved to #${to} “Noted there”.`)).toBeVisible();
  await expect(inspector(page).getByLabel(`Add a note to #${from}`)).toHaveValue('typed for the first');
  await inspector(page).getByRole('button', { name: `Show it on #${to}` }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Noted there' })).toBeVisible();
  await expect(inspector(page).getByText('a wandering remark')).toBeVisible();
});

test('Graph draws a root once it is there', async ({ page }) => {
  const next = Number(add('Before the root', 'drawn')) + 1;
  await world.app.open(page, `#/graph?root=${next}`);
  await expect(page.getByText('Could not load the graph')).toBeVisible();
  expect(Number(add('The root itself', 'drawn'))).toBe(next);
  await expect(page.getByText('Could not load the graph')).toHaveCount(0);
  await lists(page);
  await expect(row(page, 'Graph nodes', 'The root itself')).toBeVisible();
});

test('the focus stays in a list when its row goes', async ({ page }) => {
  const id = add('Leaves the report', 'left');
  await world.app.open(page, '#/reports');
  await page.getByRole('table', { name: 'Report' }).getByRole('button', { name: 'left', exact: true }).focus();
  world.app.cli('modify', id, 'project:counted');
  await expect(page.getByRole('table', { name: 'Report' }).getByRole('button', { name: 'left', exact: true })).toHaveCount(0);
  await expect(page.getByRole('table', { name: 'Report' }).locator('button:focus')).toHaveCount(1);
});

/** The list view: on when WebGL is missing, one click away when it is not. */
async function lists(page: Page): Promise<void> {
  const toggle = page.getByRole('button', { name: 'List view' });
  if (await toggle.isEnabled()) await toggle.click();
  await expect(page.getByRole('grid', { name: 'Graph nodes' })).toBeVisible();
}

test('Graph shows a new link at once, and asks first when a node is selected', async ({ page }) => {
  const root = add('Follow root', 'drawn');
  await world.app.open(page, `#/graph?root=${root}`);
  await lists(page);
  await expect(row(page, 'Graph nodes', 'Follow root')).toBeVisible();
  world.app.cli('dep', root, add('First blocker', 'drawn'));
  await expect(row(page, 'Graph nodes', 'First blocker')).toBeVisible();

  await row(page, 'Graph nodes', 'Follow root').click();
  world.app.cli('dep', root, add('Second blocker', 'held'));
  await expect(page.getByText('The graph has changed since it was drawn.')).toBeVisible();
  await expect(row(page, 'Graph nodes', 'Second blocker')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show the changes' }).click();
  await expect(row(page, 'Graph nodes', 'Second blocker')).toBeVisible();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Follow root' })).toBeVisible();
  await expect(page.getByText('The graph has changed since it was drawn.')).toHaveCount(0);
});

/** Press on an empty corner of the canvas and pull, without letting go. */
async function pull(page: Page, canvas: Locator): Promise<void> {
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + box.height - 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 60, box.y + box.height - 50, { steps: 5 });
}

test('the canvas waits for a drag to end, and then shows it without a click', async ({ page }) => {
  const root = add('Drag root', 'dragged');
  await world.app.open(page, `#/graph?root=${root}`);
  const canvas = page.getByTestId('graph-canvas');
  test.skip(!(await page.getByRole('button', { name: 'List view' }).isEnabled()), 'no WebGL in this browser');
  await expect(page.getByText(/^2 nodes/)).toBeVisible();
  await expect(canvas.locator('canvas').first()).toBeAttached();
  await pull(page, canvas);
  world.app.cli('dep', root, add('Dragged blocker', 'dragged'));
  await expect(page.getByText('The graph has changed since it was drawn.')).toBeVisible();
  await expect(page.getByText(/^2 nodes/)).toBeVisible();
  await page.mouse.up();
  await expect(page.getByText(/^3 nodes/)).toBeVisible();
  await expect(page.getByText('The graph has changed since it was drawn.')).toHaveCount(0);
});

test('Charts redraw in place', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap');
  const picture = page.getByRole('img', { name: /^Treemap: / });
  await expect(picture).toBeVisible();
  await picture.evaluate((element) => element.setAttribute('data-first', ''));
  add('Charted since', 'charted');
  await expect(page.locator('svg[data-first] title').filter({ hasText: 'Charted since' })).toHaveCount(1);
});
