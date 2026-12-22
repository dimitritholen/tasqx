import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

/** Charts: each of the four, through the data table every figure carries. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('init', 'beta');
  seed.cli('add', 'Lay the base', 'project:alpha', 'est:2h'); // #1
  seed.cli('add', 'Build on it', 'project:alpha', '+ui'); // #2
  seed.cli('dep', '2', '1');
  // #3's life spread over three days, so the flow has history to draw.
  seed.cliAt(3, 'add', 'Beta work', 'project:beta');
  seed.cliAt(2, 'start', '3');
  seed.cliAt(1, 'done', '3');
});

const undone = scratchApp((seed) => {
  seed.cliAt(3, 'add', 'Cancelled by an agent');
  seed.callAt(2, 'task.modify', { ref: 1, set: { status: 'cancelled' } });
  seed.cliAt(1, 'undo');
});

async function chart(page: Page, label: RegExp): Promise<void> {
  const tab = page.getByRole('tablist', { name: 'Chart' }).getByRole('tab', { name: label });
  await tab.click();
  await expect(tab).toHaveAttribute('aria-selected', 'true');
}

async function dataTable(page: Page, name: string) {
  await page.getByText('Data table').click();
  return page.getByRole('table', { name });
}

test('the DAG draws the dependency and lists it', async ({ page }) => {
  await world.app.open(page, '#/charts');
  await chart(page, /^Dependencies/);
  const table = await dataTable(page, 'Dependencies');
  await expect(table.getByRole('row').filter({ hasText: '#1 Lay the base' })).toContainText('#2 Build on it');
});

test('a DAG node opens its task in the inspector', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=dag');
  await page.getByRole('button', { name: /^#2 Build on it,/ }).click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Build on it' })).toBeVisible();
});

test('the treemap groups tasks by project and tag', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap');
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Build on it' })).toContainText('alpha');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toHaveCount(0);
});

test('the switch adds closed tasks to the treemap', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap');
  // Controlled by the route: the box ticks once the hash has changed.
  await page.getByLabel('Include closed and proposed').click();
  await expect(page).toHaveURL(/done=1/);
  await expect(page.getByLabel('Include closed and proposed')).toBeChecked();
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toBeVisible();
});

test('the project filter scopes a chart', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=treemap&done=1');
  await page.getByRole('combobox', { name: 'Project' }).selectOption({ label: 'beta' });
  const table = await dataTable(page, 'Tasks by project and tag');
  await expect(table.getByRole('row').filter({ hasText: 'Beta work' })).toBeVisible();
  await expect(table.getByRole('row').filter({ hasText: 'Lay the base' })).toHaveCount(0);
});

test('the flow replays each day from the events', async ({ page }) => {
  await world.app.open(page, '#/charts');
  const chart = page.getByRole('slider', { name: /^Burn-up/ });
  await expect(chart).toHaveAccessibleName(/to today: 1 done, 2 open$/);
  await chart.focus();
  // #3 was added three days ago, started a day later and done yesterday.
  const said = [/today, scope 3, done 1, active 0, not running 2$/, /scope 1, done 1, active 0, not running 0$/, /scope 1, done 0, active 1, not running 0$/, /scope 1, done 0, active 0, not running 1$/, /scope 0,/];
  for (const words of said) {
    await expect(chart).toHaveAttribute('aria-valuetext', words);
    await page.keyboard.press('ArrowLeft');
  }
});

test('an undone cancel through task.modify is open again on the days after it', async ({ page }) => {
  await undone.app.open(page, '#/charts');
  const chart = page.getByRole('slider', { name: /^Burn-up/ });
  await expect(chart).toHaveAccessibleName(/to today: 0 done, 1 open$/);
  await chart.focus();
  // Added three days ago, cancelled a day later, and that was undone yesterday.
  for (const words of [/today, scope 1,/, /scope 1, done 0, active 0, not running 1$/, /scope 0,/, /scope 1, done 0, active 0, not running 1$/, /scope 0,/]) {
    await expect(chart).toHaveAttribute('aria-valuetext', words);
    await page.keyboard.press('ArrowLeft');
  }
  await expect(page.getByText(/without a usable log/)).toHaveCount(0);
});

test('with text twice the size on the smallest window, a chart’s keys give way and the connection word stays whole', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, '#/charts');
  await page.addStyleTag({ content: ':root, :root[data-theme] { --fs-label: 22px !important; --fs-meta: 24px !important; }' });
  await page.getByRole('slider', { name: /^Done per day/ }).focus();
  const strip = page.getByTestId('key-strip');
  const word = (await strip.getByText('● live').boundingBox())!;
  expect(word.x).toBeGreaterThanOrEqual(0);
  expect(word.x + word.width).toBeLessThanOrEqual(640);
  // A key that does not fit is gone, not cut in half.
  const cut = await strip.locator('.keystrip-key').evaluateAll((keys) => {
    const bar = document.querySelector('.keystrip')!.getBoundingClientRect();
    const status = document.querySelector('.keystrip-status')!.getBoundingClientRect();
    return keys.map((key) => key.getBoundingClientRect()).filter((box) => box.top < bar.bottom && box.right > status.left).length;
  });
  expect(cut).toBe(0);
});

test('labels twice the size thin out and stay apart, inside the plot', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 700 });
  for (const [address, plots] of [['#/charts', 2], ['#/dashboard', 1]] as const) {
    await world.app.open(page, address);
    await page.addStyleTag({ content: ':root, :root[data-theme] { --fs-label: 24px !important; }' });
    const charts = page.getByRole('slider');
    await expect(charts).toHaveCount(plots);
    for (const chart of await charts.all()) {
      await expect.poll(() => chart.locator('text').first().evaluate((el) => getComputedStyle(el).fontSize)).toBe('24px');
      await expect
        .poll(() =>
          chart.evaluate((plot) => {
            const frame = plot.getBoundingClientRect();
            const boxes = [...plot.querySelectorAll('text')].map((el) => el.getBoundingClientRect());
            const outside = boxes.filter((box) => box.left < frame.left - 1 || box.right > frame.right + 1).length;
            const crossed = boxes.filter((a, at) =>
              boxes.slice(at + 1).some((b) => a.left < b.right && b.left < a.right && a.top + 6 < b.bottom - 6 && b.top + 6 < a.bottom - 6),
            ).length;
            return { outside, crossed };
          }),
        )
        .toEqual({ outside: 0, crossed: 0 });
    }
  }
});

test('the Sky lists every task in its data table', async ({ page }) => {
  await world.app.open(page, '#/charts?chart=sky');
  await expect(page.getByText(/^Sky: 2 tasks around \d+ project stars$/).first()).toBeVisible();
  await expect(page.locator('.sky-frame canvas')).toBeVisible();
  const frame = (await page.locator('.sky-frame').boundingBox())!;
  const panel = (await page.locator('.chart-panel').boundingBox())!;
  expect(frame.x + frame.width).toBeLessThanOrEqual(panel.x + panel.width);
  const table = await dataTable(page, 'Tasks');
  await expect(table.getByRole('button', { name: '#1 Lay the base' })).toBeVisible();
  await expect(table.getByRole('button', { name: '#2 Build on it' })).toBeVisible();
});

// Last on purpose: it finishes a task in the store every test here shares.
test('the flow follows a task the CLI finishes, without a refresh', async ({ page }) => {
  await world.app.open(page, '#/charts');
  const chart = page.getByRole('slider', { name: /^Burn-up/ });
  await expect(chart).toHaveAccessibleName(/1 done, 2 open$/);
  world.app.cli('done', '1');
  await expect(chart).toHaveAccessibleName(/2 done, 1 open$/);
  await expect(page.getByRole('slider', { name: /^Done per day over 26 weeks, 2 in all$/ })).toBeVisible();
});
