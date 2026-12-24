import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Page } from '@playwright/test';

import { removeScratch, scratchFolder } from '../../src/test/scratchFolder';
import { expect, inspector, scratchApp, test, type Seeder } from '../harness';

/**
 * The pictures of the Desktop app page (docs/wiki/Desktop-App.md): the
 * dashboard, the charts and the task pane, in the light and the dark theme.
 * A scratch daemon and store with invented tasks, as in every e2e file, so no
 * real task ever shows. `npm run captures` from apps/tasqx-desktop writes them
 * to docs/wiki/img; take them again after a change to these screens. `npm run
 * e2e` runs this file too, so that it keeps working, and leaves the page's
 * pictures alone: its own go to a scratch folder, removed after the last one.
 */

let ownDir: string | undefined;

/**
 * Where the pictures go: only the config of `npm run captures` names the folder
 * of the page. Any other run makes one nobody can have put a link in before it.
 */
const imagesDir = (): string =>
  (test.info().config.metadata['images'] as string | undefined) ?? (ownDir ??= scratchFolder());

test.afterAll(() => {
  if (ownDir !== undefined) removeScratch(ownDir);
});

const world = scratchApp((seed) => {
  history(seed);
  openTasks(seed);
});

/** Eleven tasks done over the last thirty days, so the charts have something to draw. */
function history(seed: Seeder): void {
  seed.cli('init', 'website');
  seed.cli('init', 'home');
  const done: [number, number, string[]][] = [
    [29, 26, ['Pick a colour scheme', 'project:website', '+design']],
    [27, 22, ['Write the about page', 'project:website', '+copy']],
    [25, 21, ['Book the plumber', 'project:home']],
    [21, 17, ['Set up the build', 'project:website', '+build', 'est:3h']],
    [19, 14, ['Draw the logo', 'project:website', '+design']],
    [16, 12, ['Pay the energy bill', 'project:home']],
    [14, 9, ['Add the contact form', 'project:website', '+build']],
    [11, 7, ['Fix the dripping tap', 'project:home']],
    [9, 4, ['Write the pricing copy', 'project:website', '+copy']],
    [6, 2, ['Compress the images', 'project:website', '+build']],
    [5, 1, ['Clean the gutters', 'project:home']],
  ];
  let id = 0;
  for (const [added, finished, args] of done) {
    id += 1;
    seed.cliAt(added, 'add', ...args);
    seed.cliAt(finished + 1, 'start', String(id));
    seed.cliAt(finished, 'done', String(id));
  }
}

/** Seven open tasks: one running with a note and checks, two waiting for it, one late. */
function openTasks(seed: Seeder): void {
  seed.cliAt(12, 'add', 'Ship the pricing page', 'project:website', '!H', '+launch', 'est:4h'); // 12
  seed.cliAt(10, 'add', 'Test the checkout on a phone', 'project:website', '+launch'); // 13
  seed.cliAt(8, 'add', 'Renew the TLS certificate', 'project:website', '+ops'); // 14
  seed.cliAt(7, 'add', 'Write the launch post', 'project:website', '+copy', '+launch'); // 15
  seed.cliAt(4, 'add', 'Order new curtains', 'project:home', '!L'); // 16
  seed.cliAt(3, 'add', 'Call the bank about the mortgage', 'project:home', '!M'); // 17
  seed.cliAt(2, 'add', 'Plan the garden', 'project:home', '+someday'); // 18
  // Due dates from today, not from the day each task was added.
  seed.cli('modify', '12', 'due:in 3 days');
  seed.cli('modify', '13', 'due:in 5 days');
  seed.cli('modify', '14', 'due:yesterday');
  seed.cli('modify', '17', 'due:in 2 days');
  seed.cli('dep', '15', '12');
  seed.cli('dep', '13', '12');
  seed.cli('annotate', '12', 'The prices come from the sheet the owner sent on Monday.');
  seed.cli('check', 'add', '12', 'Prices match the sheet');
  seed.cli('check', 'add', '12', 'The page reads well on a phone');
  seed.cli('start', '12');
}

const THEMES = ['light', 'dark'] as const;

const QUALITY = 0.6;

type Clip = { x: number; y: number; width: number; height: number };

/**
 * Each picture is cut to the part the page talks about, so the site carries
 * fewer bytes and a phone shows it larger.
 */
const CLIPS: Record<'dashboard' | 'charts' | 'pane', Clip> = {
  // The screens in the sidebar, the tiles and the queue.
  dashboard: { x: 0, y: 0, width: 868, height: 510 },
  // The chart tabs, the project and period, and the burn-up with its data table.
  charts: { x: 220, y: 52, width: 1060, height: 478 },
  // The pane alone, down to the annotations.
  pane: { x: 897, y: 0, width: 383, height: 715 },
};

async function snap(page: Page, name: string, clip: Clip): Promise<void> {
  const out = imagesDir();
  mkdirSync(out, { recursive: true });
  // Let the charts finish drawing and the clock settle on the minute.
  await page.waitForTimeout(800);
  const png = (await page.screenshot({ clip })).toString('base64');
  writeFileSync(join(out, `${name}.webp`), await webp(page, png));
}

/**
 * The screenshot as WebP, which Chromium encodes: half the bytes of the PNG,
 * and the site carries every picture inside its one file.
 */
async function webp(page: Page, png: string): Promise<Buffer> {
  const url = await page.evaluate(async ({ data, quality }) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = document.createElement('canvas');
    canvas.width = image.width;
    canvas.height = image.height;
    canvas.getContext('2d')?.drawImage(image, 0, 0);
    return canvas.toDataURL('image/webp', quality);
  }, { data: png, quality: QUALITY });
  return Buffer.from(url.slice(url.indexOf(',') + 1), 'base64');
}

async function themed(page: Page, theme: (typeof THEMES)[number], hash: string): Promise<void> {
  await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
  await world.app.open(page, hash);
}

test.use({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });

for (const theme of THEMES) {
  test(`the dashboard, ${theme}`, async ({ page }) => {
    await themed(page, theme, '#/dashboard');
    await expect(page.getByRole('grid', { name: 'Working set' })).toBeVisible();
    await snap(page, `desktop-dashboard-${theme}`, CLIPS.dashboard);
  });

  test(`the charts, ${theme}`, async ({ page }) => {
    await themed(page, theme, '#/charts');
    await expect(page.getByRole('tablist', { name: 'Chart' })).toBeVisible();
    // The invented history spans 30 days, so 4 weeks fills the chart.
    await page.getByRole('button', { name: '4 weeks' }).click();
    await expect(page.getByText(/^Reading the event log/)).toHaveCount(0);
    await snap(page, `desktop-charts-${theme}`, CLIPS.charts);
  });

  test(`the task pane, ${theme}`, async ({ page }) => {
    await themed(page, theme, '#/tasks?sel=12');
    await page.keyboard.press('i');
    await expect(inspector(page).getByRole('heading', { level: 2, name: 'Ship the pricing page' })).toBeVisible();
    await snap(page, `desktop-task-pane-${theme}`, CLIPS.pane);
  });
}
