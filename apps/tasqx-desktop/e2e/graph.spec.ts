import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

/**
 * The Graph: a neighbourhood read through graph.query, shown as the node and
 * edge lists (the canvas is WebGL, which a headless browser may or may not
 * have; the lists are the same data either way).
 */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'Graph root', 'project:alpha'); // #1
  seed.cli('add', 'Graph blocker', 'project:alpha'); // #2
  seed.cli('dep', '1', '2');
  seed.cli('init', 'beta');
  seed.cli('add', 'Graph stranger', 'project:beta'); // #3, linked to nothing but its own project
});

/** The list view: on when WebGL is missing, one click away when it is not. */
async function lists(page: Page): Promise<void> {
  const toggle = page.getByRole('button', { name: 'List view' });
  if (await toggle.isEnabled()) await toggle.click();
  await expect(page.getByRole('grid', { name: 'Graph nodes' })).toBeVisible();
}

function node(page: Page, label: string) {
  return page.getByRole('grid', { name: 'Graph nodes' }).getByRole('row').filter({ hasText: label });
}

test('a task root shows its neighbourhood: the task, its blocker and its project', async ({ page }) => {
  await world.app.open(page, '#/graph?root=1');
  await lists(page);
  await expect(node(page, 'Graph root')).toBeVisible();
  await expect(node(page, 'Graph blocker')).toBeVisible();
  // The project node, not the task rows whose Project column also says alpha.
  await expect(node(page, 'alpha').filter({ has: page.getByRole('gridcell', { name: 'project', exact: true }) })).toBeVisible();
  const edges = page.getByRole('grid', { name: 'Graph edges' });
  await expect(edges.getByRole('row').filter({ hasText: 'Graph blocker' }).first()).toBeVisible();
});

test('a node opens in the inspector, and Make root walks to it', async ({ page }) => {
  await world.app.open(page, '#/graph?root=1');
  await lists(page);
  await node(page, 'Graph blocker').click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Graph blocker' })).toBeVisible();
  await inspector(page).getByRole('button', { name: 'Make root' }).click();
  await expect(page).toHaveURL(/root=task%3A/);
  await expect(node(page, 'Graph blocker')).toBeVisible();
});

test('Open in detail takes a task node to the Tasks inspector', async ({ page }) => {
  await world.app.open(page, '#/graph?root=1');
  await lists(page);
  await node(page, 'Graph root').click();
  await inspector(page).getByRole('button', { name: 'Open in detail' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Graph root' })).toBeVisible();
});

test('the Root field takes a task number, and refuses nonsense', async ({ page }) => {
  await world.app.open(page, '#/graph?root=1');
  await lists(page);
  const root = page.getByLabel('Root');
  await root.fill('3');
  await root.press('Enter');
  await expect(page).toHaveURL(/root=3/);
  await expect(node(page, 'Graph stranger')).toBeVisible();
  await expect(node(page, 'Graph blocker')).toHaveCount(0);
  await root.fill('not a ref!');
  await root.press('Enter');
  await expect(root).toHaveAttribute('aria-invalid', 'true');
});

test('Find on graph focuses a node on screen', async ({ page }) => {
  await world.app.open(page, '#/graph?root=1');
  await lists(page);
  const find = page.getByLabel('Find on graph');
  await find.fill('blocker');
  await find.press('Enter');
  await expect(page.getByText('Focused "Graph blocker".')).toBeVisible();
});

/** The top of the graph's box, and that of the drawing in it. */
async function tops(page: Page): Promise<{ box: number; drawing: number }> {
  const box = page.getByTestId('graph-canvas');
  const [outer, inner] = [await box.boundingBox(), await box.locator('canvas').first().boundingBox()];
  return { box: Math.round(outer!.y), drawing: Math.round(inner!.y) };
}

for (const size of [{ width: 1280, height: 800 }, { width: 640, height: 480 }]) {
  test(`the drawing scrolls with its box, and the node in it can be clicked, at ${size.width}x${size.height}`, async ({ page }) => {
    await page.setViewportSize(size);
    // One node with nothing linked to it is drawn in the middle.
    const { id } = world.app.json<{ id: string }>('memory', 'add', `Alone at ${size.width}`, 'Linked to nothing');
    await world.app.open(page, `#/graph?root=memory:${id}`);
    test.skip(!(await page.getByRole('button', { name: 'List view' }).isEnabled()), 'no WebGL in this browser');
    const box = page.getByTestId('graph-canvas');
    await expect(box.locator('canvas').first()).toBeAttached();
    const before = await tops(page);
    // Beside the box: over it the wheel zooms.
    await page.getByRole('main').hover({ position: { x: 5, y: 150 } });
    await page.mouse.wheel(0, 200);
    await expect.poll(async () => (await tops(page)).box).toBe(before.box - 200);
    const { box: top, drawing } = await tops(page);
    // The border is between them.
    expect(Math.abs(drawing - top)).toBeLessThanOrEqual(1);

    await box.scrollIntoViewIfNeeded();
    const at = (await box.boundingBox())!;
    await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
    await expect(inspector(page).getByRole('heading', { level: 2, name: `Alone at ${size.width}` })).toBeVisible();
  });
}
