import type { Page } from '@playwright/test';

import { expect, inspector, test, scratchApp } from './harness';

/** The Memory Explorer: search, filters, a doc and an annotation in the inspector, add and remove. */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('memory', 'add', 'Deploy runbook', 'deploys go through the blue-green pipeline', '--project', 'alpha');
  seed.cli('memory', 'add', 'Commit style', 'subjects are lowercase conventional commits', '--standing');
  seed.cli('add', 'Fix the login', 'project:alpha');
  seed.cli('annotate', '1', 'the session cookie expired early');
});

function results(page: Page) {
  return page.getByRole('grid', { name: 'Memory search results' });
}

function result(page: Page, title: string) {
  return results(page).getByRole('row').filter({ hasText: title });
}

test('with no query the explorer lists the documents', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await expect(result(page, 'Deploy runbook')).toBeVisible();
  await expect(result(page, 'Commit style')).toContainText('standing');
});

test('a search finds a document by its words', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('pipeline');
  await expect(result(page, 'Deploy runbook')).toBeVisible();
  await expect(result(page, 'Commit style')).toHaveCount(0);
});

test('a search finds an annotation, which opens its task', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('cookie');
  const hit = result(page, 'Fix the login');
  await expect(hit).toContainText('Annotation');
  await hit.click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Fix the login' })).toBeVisible();
  await expect(inspector(page).getByText('the session cookie expired early')).toBeVisible();
  await inspector(page).getByRole('button', { name: 'Open in Tasks' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Tasks' })).toBeVisible();
  await expect(page).toHaveURL(/sel=1(&|$)/);
});

test('a search that matches nothing says so', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('xylophone');
  await expect(page.getByRole('status').filter({ hasText: 'No matches' })).toBeVisible();
});

test('the type and standing filters narrow the results', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByLabel('Standing', { exact: true }).selectOption('standing');
  await expect(result(page, 'Commit style')).toBeVisible();
  await expect(result(page, 'Deploy runbook')).toHaveCount(0);
  await page.getByLabel('Standing', { exact: true }).selectOption('all');
  await page.getByRole('textbox', { name: 'Search', exact: true }).fill('cookie');
  await expect(result(page, 'Fix the login')).toBeVisible();
  await page.getByLabel('Type').selectOption('doc');
  await expect(result(page, 'Fix the login')).toHaveCount(0);
});

test('the project filter scopes the results', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByRole('combobox', { name: 'Project' }).selectOption('alpha');
  await expect(result(page, 'Deploy runbook')).toBeVisible();
  await expect(result(page, 'Commit style')).toHaveCount(0);
});

test('a document opens whole in the inspector', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await result(page, 'Deploy runbook').click();
  await expect(inspector(page).getByRole('heading', { level: 2, name: 'Deploy runbook' })).toBeVisible();
  await expect(inspector(page).getByRole('region', { name: 'Body' })).toHaveText(/deploys go through the blue-green pipeline/);
});

test('a document added from the form is stored, found and removable', async ({ page }) => {
  await world.app.open(page, '#/memory');
  await page.getByRole('button', { name: 'Add document' }).click();
  await page.getByLabel('Title').fill('Release checklist');
  await page.getByLabel('Body').fill('tag, push, wait for the release workflow');
  await page.getByLabel('Standing ruling').check();
  await page.getByRole('button', { name: 'Add document' }).click();
  await expect(result(page, 'Release checklist')).toContainText('standing');
  const stored = world.app.json<{ hits: { title: string }[] }>('memory', 'search', 'release workflow');
  expect(stored.hits.map((hit) => hit.title)).toContain('Release checklist');

  await result(page, 'Release checklist').click();
  await inspector(page).getByRole('button', { name: 'Remove document' }).click();
  await inspector(page).getByRole('button', { name: 'Confirm' }).click();
  await expect(result(page, 'Release checklist')).toHaveCount(0);
  const after = world.app.json<{ docs: { title: string }[] }>('memory', 'list');
  expect(after.docs.map((doc) => doc.title)).not.toContain('Release checklist');
});
