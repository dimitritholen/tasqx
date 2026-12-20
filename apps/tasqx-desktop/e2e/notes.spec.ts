import type { Page } from '@playwright/test';

import { expect, frameArrived, framesWith, inspector, recordFrames, sent, test, scratchApp } from './harness';

/** Notes: capture, search, the filters, and every action the inspector offers. */

const world = scratchApp((seed) => {
  seed.cli('note', 'read https://example.com/post later');
  seed.cli('note', 'a plain passing thought');
});

function list(page: Page) {
  return page.getByRole('grid', { name: 'Notes' });
}

function note(page: Page, text: string) {
  return list(page).getByRole('row').filter({ hasText: text });
}

/**
 * Open Notes and wait for its first read to land. The screen sends that read
 * 250 ms after the connection goes live, and until it lands a write's own
 * reload has no filter to repeat (`reloadNotes`), so a capture made sooner
 * sends one `note.list`, not the two `capture` waits for (task #135).
 */
async function openNotes(page: Page): Promise<void> {
  await world.app.open(page, '#/notes');
  await expect(note(page, 'a plain passing thought')).toBeVisible();
}

/** Capture through the form, and wait out both reloads it causes (see `sent`). */
async function capture(page: Page, body: string): Promise<void> {
  const settled = sent(page, 'note.list', 2);
  await page.getByLabel('Capture').fill(body);
  await page.getByLabel('Capture').press('Enter');
  await settled;
  await expect(page.getByLabel('Capture')).toHaveValue('');
  await expect(note(page, body)).toBeVisible();
}

test('the open notes are listed, a link marked as one', async ({ page }) => {
  await openNotes(page);
  await expect(note(page, 'read https://example.com/post later')).toContainText('link');
  await expect(note(page, 'a plain passing thought')).toBeVisible();
});

test('a captured note is stored and listed', async ({ page }) => {
  await openNotes(page);
  await capture(page, 'captured from the app');
  const stored = world.app.json<{ notes: { body: string }[] }>('notes');
  expect(stored.notes.map((n) => n.body)).toContain('captured from the app');
});

test('search and links-only narrow the list', async ({ page }) => {
  await openNotes(page);
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('PASSING');
  await expect(note(page, 'a plain passing thought')).toBeVisible();
  await expect(note(page, 'example.com')).toHaveCount(0);
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('');
  await page.getByLabel('Links only').check();
  await expect(note(page, 'example.com')).toBeVisible();
  await expect(note(page, 'a plain passing thought')).toHaveCount(0);
});

test('archive hides a note from Open, and unarchive brings it back', async ({ page }) => {
  await openNotes(page);
  await capture(page, 'archive me please');
  await note(page, 'archive me please').click();
  // The archive's own reload, then the one its pushed event schedules (#105).
  const settled = sent(page, 'note.list', 2);
  await inspector(page).getByRole('button', { name: 'Archive' }).click();
  await settled;
  await expect(note(page, 'archive me please')).toHaveCount(0);
  await page.getByLabel('Show').selectOption('archived');
  await note(page, 'archive me please').click();
  const unarchived = sent(page, 'note.list', 2);
  await inspector(page).getByRole('button', { name: 'Unarchive' }).click();
  await unarchived;
  await page.getByLabel('Show').selectOption('open');
  await expect(note(page, 'archive me please')).toBeVisible();
});

// Task #105: the reload a note event schedules re-runs the last ANSWERED
// filter, so a Show change inside its 300 ms debounce is superseded and the
// list stays on the old filter. Two things make the order certain:
// - the paused page clock holds both debounces, so the Show query's 250 ms
//   timer fires before the event's 300 ms one;
// - the archived query is held at the bridge until the clock has run past the
//   event's refresh deadline, so it is still unanswered when that refresh
//   runs. Nothing waits for the refresh to send a request: a fix that skips,
//   coalesces or re-aims it still reaches the outcome below.
test('a note event never undoes a newer filter', async ({ page }) => {
  await recordFrames(page);
  await page.clock.install();
  await openNotes(page);
  await capture(page, 'archived in the window');
  await note(page, 'archived in the window').click();
  await page.clock.pauseAt(new Date(Date.now() + 60_000));

  const noteEvent = '"entity":"note"';
  const before = await framesWith(page, noteEvent);
  const reloaded = sent(page, 'note.list', 1);
  await inspector(page).getByRole('button', { name: 'Archive' }).click();
  await reloaded;
  await expect(note(page, 'archived in the window')).toHaveCount(0);
  // The daemon's push for the archive has reached the page: its refresh is
  // now scheduled, waiting on the paused clock.
  await frameArrived(page, noteEvent, before);

  let release = (): void => undefined;
  const held = new Promise<void>((done) => (release = done));
  const isNoteList = (body: string, status: string): boolean =>
    body.includes('"method":"note.list"') && body.includes(`"status":"${status}"`);
  // A predicate, not a glob: the bridge URL carries `?session=`, which
  // `**/__tasqx/send` never matches, so the hold would never apply.
  await page.route((url) => url.pathname === '/__tasqx/send', async (route) => {
    if (isNoteList(route.request().postData() ?? '', 'archived')) await held;
    await route.continue();
  });
  const archivedAsked = page.waitForRequest(
    (r) => r.url().includes('/__tasqx/send') && isNoteList(r.postData() ?? '', 'archived'),
  );

  await page.getByLabel('Show').selectOption('archived');
  // Past both debounces: the Show query's 250 ms, then the event's 300 ms.
  await page.clock.runFor(1_000);
  await archivedAsked;
  release();
  await page.clock.resume();

  // Everything above is the healthy setup; only the outcome is the bug.
  test.fail(true, 'task #105: the event reload supersedes the newer Show query');
  await expect(note(page, 'archived in the window')).toBeVisible({ timeout: 5_000 });
});

test('promote to task files a task and links back to it', async ({ page }) => {
  await openNotes(page);
  await capture(page, 'promote me to a task');
  await note(page, 'promote me to a task').click();
  await inspector(page).getByRole('button', { name: 'Promote to task' }).click();
  const open = inspector(page).getByRole('button', { name: /^Open task #\d+$/ });
  await expect(open).toBeVisible();
  await open.click();
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'promote me to a task' })).toBeVisible();
});

test('promote to memory files a document', async ({ page }) => {
  await openNotes(page);
  await capture(page, 'promote me to memory');
  await note(page, 'promote me to memory').click();
  await inspector(page).getByRole('button', { name: 'Promote to memory' }).click();
  await expect(inspector(page).getByText(/^memory:/)).toBeVisible();
  const docs = world.app.json<{ docs: { body_preview: string }[] }>('memory', 'list');
  expect(docs.docs.map((doc) => doc.body_preview)).toContain('promote me to memory');
});

test('remove deletes a note after a confirm', async ({ page }) => {
  await openNotes(page);
  await capture(page, 'remove me for good');
  await note(page, 'remove me for good').click();
  await inspector(page).getByRole('button', { name: 'Remove note' }).click();
  await inspector(page).getByRole('button', { name: 'Confirm' }).click();
  await expect(note(page, 'remove me for good')).toHaveCount(0);
  const stored = world.app.json<{ notes: { body: string }[] }>('notes', '--all');
  expect(stored.notes.map((n) => n.body)).not.toContain('remove me for good');
});

test('a note the CLI captures appears without a refresh', async ({ page }) => {
  await openNotes(page);
  world.app.cli('note', 'noted from the terminal');
  await expect(note(page, 'noted from the terminal')).toBeVisible();
});
