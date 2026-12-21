import { expect } from '@playwright/test';
import { platform } from 'node:process';

import { launch, test, until } from './native';
import type { Native, RunningApp } from './native';
import { isMinimized, press, windowOf } from './nativeWindow';

/** The real window's close: refused over typed text, let through when told to, and never held by a page that hangs (D336). */

test.skip(platform !== 'win32', 'the close comes from the Windows message queue; the runner on Linux has no window manager to send one');

const ESCAPE = String.fromCharCode(0xe00c);

/** What the page shows: the question if there is one, and where the reader is. */
interface Shown {
  question: string | null;
  focus: string | null;
  value: string | undefined;
  caret: [number, number, string];
}

const LOOK = `
  const active = document.activeElement;
  const field = document.querySelector('[aria-label="Add an annotation to #1"]');
  return {
    question: document.querySelector('[role="alertdialog"]')?.innerText ?? null,
    focus: active.getAttribute('aria-label') ?? active.textContent,
    value: field?.value,
    caret: [field?.selectionStart, field?.selectionEnd, field?.selectionDirection],
  };`;

/** The app on #1 with `text` typed in its annotation field and part of it selected. */
async function typed(native: Native, text: string): Promise<RunningApp> {
  native.daemon.cli(['add', 'Ship the pricing page']);
  await native.daemon.start();
  const app = await launch(native);
  await app.run("location.hash = '#/tasks?sel=1';");
  const element = await until(
    'the annotation field',
    async () => {
      const field = await app.run<Record<string, string> | null>(
        `const field = document.querySelector('[aria-label="Add an annotation to #1"]');
         if (!field) document.querySelector('[aria-label="Show inspector"]')?.click();
         return field;`,
      );
      return field === null ? null : Object.values(field)[0]!;
    },
    app.left(30_000),
  );
  await app.command('POST', `/element/${element}/value`, { text });
  await app.run(`document.activeElement.setSelectionRange(3, 5, 'backward');`);
  return app;
}

const key = (app: RunningApp, value: string) =>
  app.command('POST', '/actions', {
    actions: [{ type: 'key', id: 'keys', actions: [{ type: 'keyDown', value }, { type: 'keyUp', value }] }],
  });

test('a close over typed text is refused, keeps the caret, and goes through when told to', async ({ native }) => {
  const app = await typed(native, 'my words');
  const window = windowOf(native.driver!);
  const asked = () => until('the question', async () => ((await app.run<Shown>(LOOK)).question === null ? null : true), app.left(15_000));

  // A minimised window is asked from the taskbar: the question has to be seen.
  press(window, 'minimize');
  await expect.poll(() => isMinimized(window)).toBe(true);
  press(window, 'system');
  await asked();
  const question = await app.run<Shown>(LOOK);
  expect(question.question).toContain('an annotation for #1 “Ship the pricing page”');
  expect(question.question).toContain('my words');
  expect(question.focus).toBe('Stay');
  expect(isMinimized(window)).toBe(false);
  await expect.poll(() => app.run('return document.visibilityState;')).toBe('visible');

  await key(app, ESCAPE);
  expect(await app.run<Shown>(LOOK)).toEqual({
    question: null,
    focus: 'Add an annotation to #1',
    value: 'my words',
    caret: [3, 5, 'backward'],
  });
  expect(window.runs()).toBe(true);

  press(window, 'close');
  await asked();
  // The window is gone before the click can be answered.
  await app
    .run(`[...document.querySelectorAll('[role="alertdialog"] button')].find((b) => b.textContent === 'Close anyway').click();`)
    .catch(() => undefined);
  await expect.poll(window.runs, { timeout: 10_000 }).toBe(false);
});

test('a page that hangs does not hold its window: the next close ends it', async ({ native }) => {
  const app = await typed(native, 'my words');
  const window = windowOf(native.driver!);
  // Not at once: the driver has to get its answer first.
  await app.run('setTimeout(() => { for (;;); }, 500);');
  await new Promise((done) => setTimeout(done, 1_000));
  press(window, 'system');
  // It may only be busy, so one close ends nothing.
  await new Promise((done) => setTimeout(done, 3_500));
  expect(window.runs()).toBe(true);
  press(window, 'system');
  await expect.poll(window.runs, { timeout: 10_000 }).toBe(false);
});
