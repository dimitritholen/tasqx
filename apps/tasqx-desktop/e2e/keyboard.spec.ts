import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

/**
 * The keyboard contract the restyle writes down (D307): traversal order,
 * innermost-first Esc, focus back to the opener, letters scoped away from
 * text fields, and the layout floors the shell promises at each window size.
 */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'First keyboard task', 'project:alpha', '+keys'); // #1
  seed.cli('add', 'Second keyboard task', 'project:alpha'); // #2
  seed.cli('add', 'Third keyboard task with a title long enough to need the whole title column and then some more'); // #3
});

function grid(page: Page) {
  return page.getByRole('grid', { name: 'Tasks' });
}

function row(page: Page, title: string) {
  return grid(page).getByRole('row').filter({ hasText: title });
}

/** What has focus, as a role and name a failure message can show. */
function focused(page: Page) {
  return page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null;
    if (el === null || el === document.body) return 'body';
    return `${el.getAttribute('role') ?? el.tagName.toLowerCase()}:${el.getAttribute('aria-label') ?? el.textContent?.trim().slice(0, 40) ?? ''}`;
  });
}

test('Tab starts at the skip link, then the sidebar; the skip link lands in the content', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await expect(row(page, 'First keyboard task')).toBeVisible();

  await page.keyboard.press('Tab');
  await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused();
  await page.keyboard.press('Tab');
  expect(await page.evaluate(() => document.activeElement?.closest('.sidebar') !== null)).toBe(true);

  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('main')).toBeFocused();
  // From the content, Tab reaches the screen's controls before the list.
  await page.keyboard.press('Tab');
  await expect(page.getByRole('combobox', { name: 'Saved view' })).toBeFocused();
});

test('the list is one Tab stop, and j/k move focus and selection together', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await expect(row(page, 'First keyboard task')).toBeVisible();
  await page.getByLabel('Filter').focus();

  // Tab out of the toolbar, past the sortable headers, reaches exactly one row.
  for (let step = 0; step < 12 && (await focused(page)).split(':')[0] !== 'row'; step += 1) await page.keyboard.press('Tab');
  expect((await focused(page)).startsWith('row')).toBe(true);
  await page.keyboard.press('Tab');
  expect((await focused(page)).startsWith('row')).toBe(false);
  await page.keyboard.press('Shift+Tab');

  const rows = grid(page).getByRole('row');
  await page.keyboard.press('j');
  await expect(rows.nth(2)).toBeFocused();
  await expect(rows.nth(2)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('k');
  await expect(rows.nth(1)).toBeFocused();
  await expect(rows.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(rows.nth(2)).toHaveAttribute('aria-selected', 'false');
  // The selection opens in place while the pane is closed.
  await expect(rows.nth(1)).toHaveClass(/task-row-open/);
});

test('Enter opens the pane, Esc closes it and focus goes back to the row', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  const first = row(page, 'First keyboard task');
  await first.click();
  await first.press('Enter');
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'First keyboard task' })).toBeVisible();
  await expect(page.getByTestId('key-strip')).toContainText('close pane');

  await page.keyboard.press('Escape');
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
  await expect(first).toBeFocused();
});

test('Esc is innermost first, one thing per press: palette, text field, pane, then the filter', async ({ page }) => {
  await world.app.open(page, '#/tasks?filter=project%3Aalpha&sel=1');
  await expect(row(page, 'First keyboard task')).toBeVisible();
  await page.keyboard.press('i');
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
  await page.keyboard.press('/');
  const filter = page.getByLabel('Filter');
  await expect(filter).toBeFocused();
  await page.keyboard.press('ControlOrMeta+k');
  const palette = page.getByRole('dialog', { name: 'Command palette' });
  await expect(palette).toBeVisible();
  await expect(page.getByTestId('key-strip')).toContainText('SEARCH');

  await page.keyboard.press('Escape');
  await expect(palette).toBeHidden();
  await expect(filter).toBeFocused();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(filter).not.toBeFocused();
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
  await expect(page).toHaveURL(/filter=project%3Aalpha/);

  await page.keyboard.press('Escape');
  await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();
  await expect(page).toHaveURL(/filter=project%3Aalpha/);

  // The last press clears the filter back to the default view.
  await page.keyboard.press('Escape');
  await expect(page).not.toHaveURL(/project%3Aalpha/);
  await expect(filter).toHaveValue('@working');
});

test('closing the palette and the keys sheet gives focus back to what opened them', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  const search = page.getByRole('button', { name: 'Search' });
  await search.click();
  await expect(page.getByRole('dialog', { name: 'Command palette' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(search).toBeFocused();

  const first = row(page, 'First keyboard task');
  await first.click();
  await page.keyboard.press('?');
  const sheet = page.getByRole('dialog', { name: 'Keys · Tasks' });
  await expect(sheet).toBeVisible();
  await expect(sheet).toContainText('case-sensitive');
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await expect(first).toBeFocused();
});

for (const modal of ['keys', 'palette'] as const) {
  test(`the ${modal === 'keys' ? 'keys sheet' : 'palette'} is modal: no key reaches the task behind it, and Tab stays inside`, async ({ page }) => {
    // Codex review round 1, finding 1: with Keys open over a selected task,
    // d sent task.done to it, Tab left the sheet and Ctrl+K stacked the palette.
    await world.app.open(page, '#/tasks?sel=2');
    const second = row(page, 'Second keyboard task');
    await second.click();
    await expect(second).toBeFocused();
    const writes: string[] = [];
    page.on('request', (request) => {
      const body = request.postData() ?? '';
      if (request.url().includes('/__tasqx/send') && !/"method":"(task\.(list|get)|report\.summary|project\.list|core\.capabilities|subscribe|ping)"/.test(body)) {
        writes.push(body);
      }
    });

    let dialog;
    if (modal === 'keys') {
      await page.keyboard.press('?');
      dialog = page.getByRole('dialog', { name: 'Keys · Tasks' });
    } else {
      await page.keyboard.press('ControlOrMeta+k');
      dialog = page.getByRole('dialog', { name: 'Command palette' });
    }
    await expect(dialog).toBeVisible();

    if (modal === 'keys') {
      // d is done on a selected task: behind a modal it must do nothing.
      await page.keyboard.press('d');
      await page.waitForTimeout(500);
      expect(writes).toEqual([]);
      expect(world.app.json<{ status: string }>('show', '2').status).toBe('pending');
      for (const key of ['s', 'i', 'n', 'j', 'g']) await page.keyboard.press(key);
    }
    for (let at = 0; at < 6; at++) {
      await page.keyboard.press('Tab');
      expect(await dialog.evaluate((el) => el.contains(document.activeElement))).toBe(true);
    }
    for (let at = 0; at < 6; at++) {
      await page.keyboard.press('Shift+Tab');
      expect(await dialog.evaluate((el) => el.contains(document.activeElement))).toBe(true);
    }
    await page.keyboard.press(modal === 'keys' ? 'ControlOrMeta+k' : '?');
    await expect(page.getByRole('dialog')).toHaveCount(1);
    await expect(page.getByRole('form', { name: 'New task' })).toHaveCount(0);
    await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeHidden();

    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(second).toBeFocused();
    expect(writes).toEqual([]);
    expect(world.app.json<{ status: string; start: string | null }>('show', '2')).toMatchObject({ status: 'pending' });
  });
}

test('row actions belong to the list and the pane: d from the sidebar does nothing to the selected task', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=2');
  const second = row(page, 'Second keyboard task');
  await second.click();
  await page.getByRole('navigation', { name: 'Screens' }).getByRole('link').first().focus();
  await page.keyboard.press('d');
  await page.keyboard.press('s');
  await page.waitForTimeout(500);
  expect(world.app.json<{ status: string; start?: string | null }>('show', '2')).toMatchObject({ status: 'pending' });
  await expect(second).not.toContainText('▶');
});

/** Every write the page sends: anything but the reads and the handshake. */
function recordWrites(page: Page): string[] {
  const writes: string[] = [];
  page.on('request', (request) => {
    const body = request.postData() ?? '';
    if (request.url().includes('/__tasqx/send') && !/"method":"(task\.(list|get)|report\.summary|project\.list|core\.capabilities|subscribe|ping)"/.test(body)) {
      writes.push(body);
    }
  });
  return writes;
}

test('a window opened on a selected task makes that row the Tab stop, and d writes only from the selected row', async ({ page }) => {
  // Codex review round 2, finding 1: on #/tasks?sel=2, Tab from the Due
  // header focused row 1 while row 2 stayed selected, and d marked #2 done.
  await world.app.open(page, '#/tasks?sel=2');
  const second = row(page, 'Second keyboard task');
  await expect(second).toHaveAttribute('aria-selected', 'true');
  await grid(page).getByRole('button', { name: 'Due' }).focus();
  await page.keyboard.press('Tab');
  await expect(second).toBeFocused();

  // Focus on a row that is not the selected one: no row command may write.
  const writes = recordWrites(page);
  await row(page, 'First keyboard task').focus();
  await expect(second).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('d');
  await page.keyboard.press('s');
  await page.waitForTimeout(500);
  expect(writes).toEqual([]);
  expect(world.app.json<{ status: string }>('show', '1').status).toBe('pending');
  expect(world.app.json<{ status: string }>('show', '2').status).toBe('pending');
});

test('s on the selected row starts and stops it, and d in the pane marks the pane\'s task done', async ({ page }) => {
  // The positive side of the row scope: focus on the selected row, or in the
  // pane showing it, is where row commands act. The store is restored after.
  await world.app.open(page, '#/tasks?sel=3');
  const third = row(page, 'Third keyboard task');
  await third.click();
  await expect(third).toBeFocused();
  await page.keyboard.press('s');
  await expect.poll(() => world.app.json<{ status: string }>('show', '3').status).toBe('active');
  // s toggles what the row shows, so it waits for the row to show it running.
  await expect(third).toContainText('▶');
  // The top bar's count follows the write, through the daemon's event.
  const bar = page.locator('header').first();
  await expect(bar).toContainText('1 running');
  await expect(third).toBeFocused();
  await page.keyboard.press('s');
  await expect.poll(() => world.app.json<{ status: string }>('show', '3').status).toBe('pending');
  await expect(bar).not.toContainText('running');

  await page.keyboard.press('Enter');
  const pane = page.getByRole('complementary', { name: 'Inspector' });
  await expect(pane.getByRole('heading', { name: /Third keyboard task/ })).toBeVisible();
  await pane.getByRole('button', { name: 'Edit' }).focus();
  await page.keyboard.press('d');
  await expect.poll(() => world.app.json<{ status: string }>('show', '3').status).toBe('done');
  world.app.cli('reopen', '3');
});

test('on macOS Ctrl+D, Alt+D and Ctrl+S on the selected row write nothing (D307)', async ({ page }) => {
  // Codex review round 2, finding 1: with the platform reported as MacIntel,
  // Ctrl+D sent task.done, because only Meta counted as a modifier there.
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'platform', { get: () => 'MacIntel' }));
  await world.app.open(page, '#/tasks?sel=2');
  const second = row(page, 'Second keyboard task');
  await second.click();
  await expect(second).toBeFocused();
  const writes = recordWrites(page);
  for (const chord of ['Control+d', 'Alt+d', 'Control+s', 'Meta+d']) await page.keyboard.press(chord);
  await page.waitForTimeout(500);
  expect(writes).toEqual([]);
  expect(world.app.json<{ status: string }>('show', '2').status).toBe('pending');
});

test('single letters are off while a text field has focus, and on again outside it', async ({ page }) => {
  await world.app.open(page, '#/tasks');
  await expect(row(page, 'First keyboard task')).toBeVisible();
  const filter = page.getByLabel('Filter');
  await filter.focus();
  await page.keyboard.type('n');
  await expect(filter).toHaveValue('@workingn');
  await expect(page.getByRole('form', { name: 'New task' })).toHaveCount(0);

  await page.keyboard.press('Escape');
  await page.keyboard.press('n');
  await expect(page.getByRole('form', { name: 'New task' })).toBeVisible();
});

test('g d from Tasks goes to the dashboard; it never marks the selected task done', async ({ page }) => {
  await world.app.open(page, '#/tasks?sel=2');
  await expect(row(page, 'Second keyboard task')).toBeVisible();
  await page.keyboard.press('g');
  await page.keyboard.press('d');
  await expect(page.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeVisible();
  const shown = world.app.json<{ status: string }>('show', '2');
  expect(shown.status).not.toBe('done');
});

for (const size of [
  { width: 1280, height: 800 },
  { width: 1024, height: 700 },
]) {
  test(`at ${size.width}x${size.height} the table never scrolls sideways, pane open or not, and Due is whole`, async ({ page }) => {
    await page.setViewportSize(size);
    await world.app.open(page, '#/tasks?sel=1');
    await expect(row(page, 'First keyboard task')).toBeVisible();
    for (const pane of ['closed', 'open'] as const) {
      if (pane === 'open') {
        await page.keyboard.press('i');
        await expect(page.getByRole('complementary', { name: 'Inspector' })).toBeVisible();
      }
      const overflow = await page.evaluate(() => {
        const wrap = document.querySelector('.task-table-wrap') as HTMLElement;
        const content = document.querySelector('.app-center') as HTMLElement;
        return {
          table: wrap.scrollWidth - wrap.clientWidth,
          content: content.scrollWidth - content.clientWidth,
          page: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        };
      });
      expect(overflow, `pane ${pane}`).toEqual({ table: 0, content: 0, page: 0 });
      const due = grid(page).getByRole('columnheader', { name: /^Due/ });
      const box = await due.boundingBox();
      const wrap = await page.locator('.task-table-wrap').boundingBox();
      expect(box !== null && wrap !== null && box.x + box.width <= wrap.x + wrap.width + 0.5, `pane ${pane}`).toBe(true);
    }
  });
}

test('at the 640x480 floor the sidebar is a rail, the pane overlays the list, and nothing scrolls sideways', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, '#/tasks?sel=1');
  await expect(row(page, 'First keyboard task')).toBeVisible();
  await expect(page.locator('.app-shell')).toHaveAttribute('data-rail', 'true');
  // Every rail link keeps its name.
  await expect(page.getByRole('navigation', { name: 'Screens' }).getByRole('link', { name: /^Notes/ })).toBeVisible();
  const sideways = () => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(await sideways()).toBe(0);

  await page.keyboard.press('i');
  const pane = page.getByRole('complementary', { name: 'Inspector' });
  await expect(pane).toHaveAttribute('data-overlay', 'true');
  expect(await sideways()).toBe(0);
  // Every action is whole inside the pane, the last one included (D329).
  const more = await pane.getByRole('button', { name: 'More actions for #1' }).boundingBox();
  expect(more !== null && more.x + more.width <= 640).toBe(true);
  // The pane hint leads the key strip so the floor never cuts it.
  await expect(page.getByTestId('key-strip').locator('.keystrip-esc')).toBeInViewport();
  await page.keyboard.press('Escape');
  await expect(pane).toBeHidden();
});

test('at the 640x480 floor the toolbar keeps New on the filter’s row, on one line (D307)', async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 480 });
  await world.app.open(page, '#/tasks');
  const field = await page.locator('.filter-field').boundingBox();
  const create = await page.getByRole('button', { name: 'New task' }).boundingBox();
  expect(field !== null && create !== null).toBe(true);
  expect(Math.abs(create!.y - field!.y), 'same row').toBeLessThanOrEqual(1);
  expect(create!.height, 'one line').toBeLessThanOrEqual(field!.height + 1);
});
