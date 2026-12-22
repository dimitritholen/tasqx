import type { Page } from '@playwright/test';

import { expect, frameArrived, framesWith, inspector, recordFrames, scratchApp, test } from './harness';

/** An answer the daemon gave before something changed, and that the page gets only after it (D350). */

const world = scratchApp((seed) => {
  for (const name of ['late', 'near']) seed.cli('init', name);
  seed.cli('add', 'Something to report', 'project:late');
});

const document = (title: string): string => world.app.json<{ id: string }>('memory', 'add', title, 'Words').id;
const task = (title: string, project = 'late'): string => String(world.app.json<{ short_id: number }>('add', title, `project:${project}`).short_id);
const row = (page: Page, grid: string, text: string) => page.getByRole('grid', { name: grid }).getByRole('row').filter({ hasText: text });
const go = (page: Page, hash: string) => page.evaluate((to) => void (window.location.hash = to), hash);

type LateWindow = Window & { __late?: { method: string | null; ids: string[]; held: (() => void)[] } };

/** Lets the test keep the reply to one request from the page. Call it before `open`. */
async function lateReplies(page: Page): Promise<{ next: (method: string) => Promise<void>; isHeld: () => Promise<boolean>; release: () => Promise<void> }> {
  await page.addInitScript(() => {
    const late: NonNullable<LateWindow['__late']> = { method: null, ids: [], held: [] };
    (window as LateWindow).__late = late;
    const { fetch } = window;
    window.fetch = (input, init) => {
      const body = typeof init?.body === 'string' && init.body.includes('"method"') ? (JSON.parse(init.body) as { id: string; method: string }) : null;
      if (body !== null && body.method === late.method) {
        late.ids.push(body.id);
        late.method = null;
      }
      return fetch(input, init);
    };
    const listen = EventSource.prototype.addEventListener;
    const patched = function (this: EventSource, type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) {
      const hear = (event: Event): void => {
        const deliver = (): void => (typeof listener === 'function' ? listener.call(this, event) : listener.handleEvent(event));
        const { data } = event as MessageEvent<string>;
        if (late.ids.includes((JSON.parse(data) as { id?: string }).id ?? '')) late.held.push(deliver);
        else deliver();
      };
      listen.call(this, type, type === 'message' ? hear : listener, options);
    };
    EventSource.prototype.addEventListener = patched as typeof listen;
  });
  return {
    next: (method) => page.evaluate((name) => void ((window as LateWindow).__late!.method = name), method),
    isHeld: () => page.evaluate(() => (window as LateWindow).__late!.held.length > 0),
    release: () => page.evaluate(() => (window as LateWindow).__late!.held.splice(0).forEach((deliver) => deliver())),
  };
}

test('a document that changed while Memory was away is read again after a first read that is still out', async ({ page }) => {
  const id = document('Read slowly');
  await recordFrames(page);
  const late = await lateReplies(page);
  await world.app.open(page, '#/memory');
  await late.next('memory.get');
  await row(page, 'Memory search results', 'Read slowly').click();
  await expect.poll(late.isHeld).toBe(true);
  await go(page, '#/reports');
  await expect(page.getByRole('table', { name: 'Report' })).toBeVisible();
  const seen = await framesWith(page, 'memory.update');
  world.app.cli('memory', 'update', id, '--title', 'Read since');
  await frameArrived(page, 'memory.update', seen);
  // The time in which a screen that is up would have read again.
  await page.waitForTimeout(500);
  await go(page, '#/memory');
  await expect(row(page, 'Memory search results', 'Read since')).toBeVisible();
  await late.release();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Read since' })).toBeVisible();
});

test('an expansion of the graph before does not show what waits on this one', async ({ page }) => {
  const [first, near, second] = [task('First root'), task('First neighbour'), task('Second root')];
  // In a project of its own: the one they share has the others in the picture already.
  const since = task('Second neighbour', 'near');
  world.app.cli('dep', first, near);
  const late = await lateReplies(page);
  await world.app.open(page, `#/graph?root=${first}`);
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await row(page, 'Graph nodes', 'First neighbour').click();
  await late.next('graph.query');
  await inspector(page).getByRole('button', { name: 'Expand', exact: true }).click();
  await expect.poll(late.isHeld).toBe(true);
  await go(page, `#/graph?root=${second}`);
  await row(page, 'Graph nodes', 'Second root').click();
  world.app.cli('dep', second, since);
  const notice = page.getByText(/The graph has changed/);
  await expect(notice).toBeVisible();
  await late.release();
  await page.waitForTimeout(300);
  await expect(notice).toBeVisible();
  await expect(row(page, 'Graph nodes', 'Second neighbour')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show the changes' }).click();
  await expect(row(page, 'Graph nodes', 'Second neighbour')).toBeVisible();
});
