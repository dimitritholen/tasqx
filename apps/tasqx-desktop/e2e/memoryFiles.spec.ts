import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { expect, inspector, scratchApp, test } from './harness';

/** Memory docs that are changed in the app or come from files (D357). Every folder here is in the scratch folder of this file's own daemon. */

const world = scratchApp((seed) => {
  seed.cli('init', 'site');
  seed.cli('memory', 'add', 'Commit style', 'subjects are lowercase', '--project', 'site');
  seed.cli('memory', 'add', 'Deploy runbook', 'deploys go through the pipeline', '--project', 'site');
});

function result(page: Page, title: string) {
  return page.getByRole('grid', { name: 'Memory search results' }).getByRole('row').filter({ hasText: title });
}

/** A new folder with these files in it. */
function folder(name: string, files: Record<string, string>): string {
  const dir = join(world.app.daemon.scratch, name);
  mkdirSync(dir, { recursive: true });
  for (const [file, text] of Object.entries(files)) writeFileSync(join(dir, file), text);
  return dir;
}

interface Doc {
  id: string;
  title: string;
  body: string;
  standing: boolean;
}

function stored(title: string): Doc {
  const { docs } = world.app.json<{ docs: Doc[] }>('memory', 'list');
  const { id } = docs.find((doc) => doc.title === title)!;
  return world.app.json<Doc>('memory', 'show', id);
}

async function importFolder(page: Page, dir: string): Promise<void> {
  await page.getByRole('button', { name: 'Import files' }).click();
  await page.getByLabel('Folder or .md file').fill(dir);
  await page.getByRole('button', { name: 'Import', exact: true }).click();
}

const edit = (page: Page) => inspector(page).getByRole('button', { name: 'Edit', exact: true });
const save = (page: Page) => inspector(page).getByRole('button', { name: 'Save' });

test('a doc is corrected in the pane, and stored', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await result(page, 'Commit style').click();
  await edit(page).click();
  // Room to read a text, not the one line of any other field.
  expect((await inspector(page).getByLabel('Body').boundingBox())!.height).toBeGreaterThan(150);
  await inspector(page).getByLabel('Body').fill('subjects are lowercase\nand name the defect');
  await inspector(page).getByLabel('Standing ruling').check();
  await save(page).click();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toContainText('and name the defect');
  await expect(result(page, 'Commit style')).toContainText('standing');
  expect(stored('Commit style')).toMatchObject({ body: 'subjects are lowercase\nand name the defect', standing: true });
});

test('a doc that changes under its form is not written over', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await result(page, 'Deploy runbook').click();
  await edit(page).click();
  await inspector(page).getByLabel('Title').fill('Deploy and roll back');
  world.app.cli('memory', 'update', stored('Deploy runbook').id, '--body', 'ask the owner first');
  const now = inspector(page).getByRole('region', { name: 'Stored now' });
  await expect(now).toContainText('ask the owner first');
  const yes = await inspector(page).getByRole('button', { name: 'I have read it' }).boundingBox();
  const text = (await now.boundingBox())!;
  expect(text.y + text.height).toBeLessThanOrEqual(yes!.y);
  await expect(save(page)).toBeDisabled();
  await expect(inspector(page).getByLabel('Title')).toHaveValue('Deploy and roll back');
  await inspector(page).getByRole('button', { name: 'I have read it' }).click();
  await save(page).click();
  await expect(result(page, 'Deploy and roll back')).toBeVisible();
  expect(stored('Deploy and roll back').body).toBe('ask the owner first');
});

test('a folder is imported, and again with what changed in it', async ({ page }) => {
  const dir = folder('notes', { 'one.md': '# One\n\nfirst', 'two.md': '# Two\n\nsecond', 'image.txt': 'not a doc' });
  await world.app.open(page, '#/memory');
  await importFolder(page, dir);
  await expect(page.getByText('2 added, 0 changed, 0 skipped')).toBeVisible();
  await expect(result(page, 'One')).toBeVisible();

  writeFileSync(join(dir, 'one.md'), '# One\n\nfirst, and more');
  writeFileSync(join(dir, 'three.md'), '# Three\n\nthird');
  await importFolder(page, dir);
  await expect(page.getByText('1 added, 1 changed, 1 skipped')).toBeVisible();
  expect(stored('One').body).toContain('first, and more');
});

test('a folder with a file that cannot be read imports nothing and names it', async ({ page }) => {
  const dir = folder('broken', { 'good.md': '# Good\n\nfine' });
  writeFileSync(join(dir, 'bad.md'), Buffer.from([0x23, 0x20, 0xff, 0xfe]));
  await world.app.open(page, '#/memory');
  await importFolder(page, dir);
  const form = page.getByRole('form', { name: 'Import files' });
  await expect(form.getByText('Nothing was imported, because of this file:')).toBeVisible();
  await expect(form.getByRole('listitem')).toHaveText(/bad\.md: it is not text in UTF-8$/);
  await expect(result(page, 'Good')).toHaveCount(0);
});

test('an edit of an imported doc is told what its file does to it, and a refresh does that', async ({ page }) => {
  const dir = folder('refreshed', { 'plan.md': '# Plan\n\nas written', 'gone.md': '# Gone\n\nsoon' });
  await world.app.open(page, '#/memory');
  await importFolder(page, dir);
  await result(page, 'Plan').click();
  await edit(page).click();
  await expect(inspector(page).getByRole('note')).toContainText('the text of the file replaces it');
  await inspector(page).getByLabel('Body').fill('edited here');
  await save(page).click();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toContainText('edited here');

  await inspector(page).getByRole('button', { name: 'Refresh from its file' }).click();
  await expect(inspector(page).getByText(/^The file did not change/)).toBeVisible();
  writeFileSync(join(dir, 'plan.md'), '# Plan\n\nas written later');
  await inspector(page).getByRole('button', { name: 'Refresh from its file' }).click();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toContainText('as written later');

  writeFileSync(join(dir, 'plan.md'), '# Plan\n\nas written last of all');
  rmSync(join(dir, 'gone.md'));
  await page.getByRole('button', { name: 'Refresh from files' }).click();
  await expect(page.getByText(/^1 changed, \d+ the same, 1 not found, of \d+ from a file\.$/)).toBeVisible();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toContainText('as written last of all');

  writeFileSync(join(dir, 'plan.md'), '');
  await inspector(page).getByRole('button', { name: 'Refresh from its file' }).click();
  await expect(inspector(page).getByText(/plan\.md was not taken: it has no text\. The document stays as it was\.$/)).toBeVisible();
  expect(stored('Plan').body).toContain('as written last of all');
});

test('the text of an imported doc stays text', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (request) => asked.push(request.url()));
  const dir = folder('markup', { 'page.md': '# Page\n\n<img src="https://example.invalid/x.png" onerror="document.title=\'ran\'">\n\n![x](https://example.invalid/y.png)' });
  await world.app.open(page, '#/memory');
  await importFolder(page, dir);
  await result(page, 'Page').click();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toContainText('<img src=');
  await expect(inspector(page).locator('img')).toHaveCount(0);
  expect(asked.filter((url) => url.includes('example.invalid'))).toEqual([]);
  expect(await page.title()).not.toBe('ran');
});

test('the names a doc cites are looked for in the checkout that is named', async ({ page }) => {
  const repo = join(world.app.daemon.scratch, 'site');
  folder(join('site', 'src'), { 'kept.rs': 'fn here() {}' });
  execFileSync('git', ['init', '-q', repo]);
  execFileSync('git', ['-C', repo, 'add', '.']);
  world.app.cli('memory', 'add', 'Layout', 'The parts are `src/kept.rs` and `src/old_part.rs`.', '--project', 'site');
  await world.app.open(page, '#/memory');
  await result(page, 'Layout').click();
  await inspector(page).getByLabel('Folder of the repository').fill(repo);
  await inspector(page).getByRole('button', { name: 'Check' }).click();
  const stale = inspector(page).getByRole('region', { name: 'Stale references' });
  await expect(stale.getByRole('listitem')).toHaveText(['src/old_part.rs']);
});
