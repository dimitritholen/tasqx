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

/** Longer than Sigma takes to zoom one step. */
const ZOOM_MS = 500;

/** Put the pointer in the part of the graph's box that is on screen, left of and above its middle. */
async function hoverBox(page: Page): Promise<{ fromMiddle: number }> {
  const at = (await page.getByTestId('graph-canvas').boundingBox())!;
  const fromMiddle = 100;
  await page.mouse.move(at.x + at.width / 2 - fromMiddle, at.y + 5);
  return { fromMiddle };
}

/** Where the first painted pixels of the labels are in the drawing, which only a zoom or a pan changes. */
async function labelAt(page: Page): Promise<{ left: number; top: number }> {
  const canvas = page.getByTestId('graph-canvas').locator('canvas.sigma-labels');
  const read = () =>
    canvas.evaluate((element: HTMLCanvasElement) => {
      const { width, height } = element;
      const { data } = element.getContext('2d')!.getImageData(0, 0, width, height);
      const at = { left: width, top: height };
      for (let i = 3; i < data.length; i += 4) {
        if (data[i] === 0) continue;
        const pixel = (i - 3) / 4;
        at.left = Math.min(at.left, pixel % width);
        at.top = Math.min(at.top, Math.floor(pixel / width));
      }
      return at.left === width ? null : at;
    });
  await expect.poll(read, 'a label is drawn').not.toBeNull();
  return (await read())!;
}

/** Open the graph of one node with nothing linked to it, which is drawn in the middle. */
async function openAlone(page: Page, title: string): Promise<string> {
  const { id } = world.app.json<{ id: string }>('memory', 'add', title, 'Linked to nothing');
  await world.app.open(page, `#/graph?root=memory:${id}`);
  test.skip(!(await page.getByRole('button', { name: 'List view' }).isEnabled()), 'no WebGL in this browser');
  await expect(page.getByTestId('graph-canvas').locator('canvas').first()).toBeAttached();
  return id;
}

for (const size of [{ width: 1280, height: 800 }, { width: 640, height: 480 }]) {
  test(`the drawing scrolls with its box, and the node in it can be clicked, at ${size.width}x${size.height}`, async ({ page }) => {
    await page.setViewportSize(size);
    await openAlone(page, `Alone at ${size.width}`);
    const box = page.getByTestId('graph-canvas');
    // In the small window the box starts below the fold.
    await box.scrollIntoViewIfNeeded();
    const before = await tops(page);
    const label = await labelAt(page);
    await hoverBox(page);
    await page.mouse.wheel(0, -100);
    await expect.poll(async () => (await tops(page)).box).toBe(before.box + 100);
    const { box: top, drawing } = await tops(page);
    // The border is between them.
    expect(Math.abs(drawing - top)).toBeLessThanOrEqual(1);
    await page.waitForTimeout(ZOOM_MS);
    expect(await labelAt(page), 'the wheel only scrolls').toEqual(label);

    await box.scrollIntoViewIfNeeded();
    const at = (await box.boundingBox())!;
    await page.mouse.click(at.x + at.width / 2, at.y + at.height / 2);
    await expect(inspector(page).getByRole('heading', { level: 2, name: `Alone at ${size.width}` })).toBeVisible();
  });
}

test('a click on the empty canvas clears the selection and shows what waited, and a drag that ends there does not', async ({ page }) => {
  const id = await openAlone(page, 'Alone selected');
  const news = page.getByText('The graph has changed since it was drawn.');
  const heading = inspector(page).getByRole('heading', { level: 2, name: 'Alone selected' });
  const at = async (dx: number, dy: number): Promise<[number, number]> => {
    const canvas = page.getByTestId('graph-canvas');
    await canvas.scrollIntoViewIfNeeded();
    const box = (await canvas.boundingBox())!;
    return [box.x + box.width / 2 + dx, box.y + box.height / 2 + dy];
  };
  await page.mouse.click(...(await at(0, 0)));
  await expect(heading).toBeVisible();
  world.app.cli('memory', 'update', id, '--title', 'Alone renamed');
  await expect(news).toBeVisible();

  // Quick: Sigma hears of one move, and calls it a click.
  await page.mouse.move(...(await at(-150, -60)));
  await page.mouse.down();
  await page.mouse.move(...(await at(-100, -60)));
  await page.mouse.up();
  await page.waitForTimeout(ZOOM_MS);
  await expect(heading).toBeVisible();
  await expect(news).toBeVisible();

  await page.mouse.click(...(await at(-150, -60)));
  await expect(inspector(page)).toBeHidden();
  await expect(news).toBeHidden();
  await page.getByRole('button', { name: 'List view' }).click();
  await expect(node(page, 'Alone renamed')).toHaveAttribute('aria-selected', 'false');
});

test('a click on the selected node opens the pane that Esc closed', async ({ page }) => {
  await openAlone(page, 'Alone and closed');
  const canvas = page.getByTestId('graph-canvas');
  const heading = inspector(page).getByRole('heading', { level: 2, name: 'Alone and closed' });
  const click = async (): Promise<void> => {
    await canvas.scrollIntoViewIfNeeded();
    const box = (await canvas.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  };
  await click();
  await expect(heading).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(inspector(page)).toBeHidden();
  // A second click soon after is a double one.
  await page.waitForTimeout(ZOOM_MS);
  await click();
  await expect(heading).toBeVisible();

  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'List view' }).click();
  await node(page, 'Alone and closed').click();
  await expect(heading).toBeVisible();
});

test('the drawing is as wide as its box after the pane opens and closes, without a click, and is then left alone', async ({ page }) => {
  await openAlone(page, 'Alone and resized');
  const canvas = page.getByTestId('graph-canvas');
  const width = () => canvas.evaluate((element: HTMLElement) => element.offsetWidth);
  const spare = () => canvas.evaluate((element: HTMLElement) => element.offsetWidth - element.querySelector('canvas')!.offsetWidth);
  // Sigma writes the width of a canvas each time it takes another size.
  await canvas.evaluate((element) => {
    const seen = { resized: 0 };
    Object.assign(window, { seen });
    new MutationObserver((changes) => (seen.resized += changes.length)).observe(element.querySelector('canvas')!, { attributeFilter: ['width'] });
  });
  const resized = () => page.evaluate(() => (window as unknown as { seen: { resized: number } }).seen.resized);

  const wide = await width();
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await expect(inspector(page)).toBeVisible();
  expect(await width()).toBeLessThan(wide);
  await expect.poll(spare, 'with the pane open').toBe(0);
  await page.keyboard.press('Escape');
  await expect(inspector(page)).toBeHidden();
  expect(await width()).toBe(wide);
  await expect.poll(spare, 'after it closed').toBe(0);
  await page.waitForTimeout(ZOOM_MS);
  expect(await resized(), 'once for each').toBe(2);
});

test('the drawing is as wide as its box again in the next frame, when the pane opened and closed within one', async ({ page }) => {
  await openAlone(page, 'Alone and quick');
  const canvas = page.getByTestId('graph-canvas');
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  // The click redraws at the width beside the pane. Esc follows in the same task, so no frame shows that width.
  await canvas.evaluate((element: HTMLElement) => {
    const drawing = element.querySelector('canvas')!;
    const wide = element.offsetWidth;
    const frame = () => new Promise(requestAnimationFrame);
    const quick = new Promise((resolve) => {
      const watch = new MutationObserver(async () => {
        watch.disconnect();
        const beside = wide - drawing.offsetWidth;
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true }));
        do await frame();
        while (element.offsetWidth !== wide);
        // An observer is told after the callbacks of a frame.
        await frame();
        resolve({ beside, spare: wide - drawing.offsetWidth });
      });
      watch.observe(drawing, { attributeFilter: ['width'] });
    });
    Object.assign(window, { quick });
  });
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  const { beside, spare } = await page.evaluate(() => (window as unknown as { quick: Promise<{ beside: number; spare: number }> }).quick);
  expect(beside, 'the pane took its room').toBeGreaterThan(100);
  expect(spare).toBe(0);
});

test('a wheel turn that brings the drawing under the pointer does not zoom it', async ({ page }) => {
  await openAlone(page, 'Alone above');
  const before = await tops(page);
  const label = await labelAt(page);
  const main = (await page.getByRole('main').boundingBox())!;
  await page.mouse.move(main.x + main.width / 2, before.box - 50);
  await page.mouse.wheel(0, 200);
  await expect.poll(async () => (await tops(page)).box).toBe(before.box - 200);
  await page.waitForTimeout(ZOOM_MS);
  expect(await labelAt(page)).toEqual(label);
});

test('Ctrl and the wheel zoom the drawing around the pointer, and neither scroll nor zoom the page', async ({ page }) => {
  await openAlone(page, 'Alone zoomed');
  await expect(page.getByTestId('key-strip')).toContainText('Ctrl wheelzoom');
  // Kept, as Sigma stops the event on its way up.
  await page.evaluate(() => {
    const seen: Event[] = [];
    Object.assign(window, { seen });
    window.addEventListener('wheel', (event) => seen.push(event), { capture: true, passive: true });
  });
  const pageZoom = () => page.evaluate(() => [window.devicePixelRatio, window.visualViewport!.scale, window.innerWidth]);
  const [top, zoom, label] = [await tops(page), await pageZoom(), await labelAt(page)];
  const { fromMiddle } = await hoverBox(page);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -100);
  await page.waitForTimeout(ZOOM_MS);
  await page.keyboard.up('Control');

  // The node is right of the pointer, so it goes further right: by 0.7 of that distance, as one step is a factor 1.7.
  const moved = (await labelAt(page)).left - label.left;
  expect(Math.abs(moved - 0.7 * fromMiddle)).toBeLessThan(10);
  expect(await tops(page)).toEqual(top);
  expect(await pageZoom()).toEqual(zoom);
  const prevented = await page.evaluate(() => (window as unknown as { seen: Event[] }).seen.map((event) => event.defaultPrevented));
  expect(prevented).toEqual([true]);
});

/**
 * WCAG contrast of the label of the highlighted node on its box, as painted:
 * the colour most of the box has, and the pixel that differs most from it. A
 * letter's middle has the full colour. Null while nothing is drawn.
 */
function labelContrast(page: Page): Promise<number | null> {
  return page.locator('canvas.sigma-hovers').evaluate((element: HTMLCanvasElement) => {
    const { data } = element.getContext('2d')!.getImageData(0, 0, element.width, element.height);
    const counts = new Map<string, number>();
    for (let i = 0; i < data.length; i += 4) {
      // The shadow around the box is not opaque.
      if (data[i + 3] !== 255) continue;
      const colour = [data[i], data[i + 1], data[i + 2]].join();
      counts.set(colour, (counts.get(colour) ?? 0) + 1);
    }
    if (counts.size === 0) return null;
    const light = (colour: string) => {
      const [r, g, b] = colour.split(',').map((v) => (Number(v) / 255 <= 0.03928 ? Number(v) / 255 / 12.92 : ((Number(v) / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! + 0.05;
    };
    const ground = light([...counts].reduce((most, one) => (one[1] > most[1] ? one : most))[0]);
    return Math.max(...[...counts.keys()].map((colour) => Math.max(light(colour) / ground, ground / light(colour))));
  });
}

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: the label of a hovered and of a selected node reads on its box`, async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
    await openAlone(page, `Label in ${theme}`);
    await labelAt(page);
    expect(await labelContrast(page)).toBeNull();
    const box = (await page.getByTestId('graph-canvas').boundingBox())!;
    const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await page.mouse.move(middle.x, middle.y, { steps: 3 });
    await expect.poll(() => labelContrast(page), 'hovered').toBeGreaterThanOrEqual(4.5);
    await page.mouse.click(middle.x, middle.y);
    await expect(inspector(page).getByRole('heading', { level: 2, name: `Label in ${theme}` })).toBeVisible();
    await page.mouse.move(box.x + 5, box.y + 5);
    await expect.poll(() => labelContrast(page), 'selected').toBeGreaterThanOrEqual(4.5);
  });
}
