import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { whenReadsAreOut } from './App';
import { ConnectionController } from './api';
import { DashboardStore } from './state/store';
import { FakeTransport } from './test/fakeTransport';

// D307: the window connects before React renders, and lays the shell out once
// the baseline's reads are in flight, so their replies never queue behind the
// shell's first layout one hop at a time.

function parts() {
  const transport = new FakeTransport();
  const store = new DashboardStore();
  const controller = new ConnectionController({ transport, loadBaseline: async () => {} });
  return { transport, store, controller };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('the shell waits for the page read to leave, and no longer', async () => {
  const { store, controller } = parts();
  let out = false;
  void whenReadsAreOut(controller, store, 50).then(() => {
    out = true;
  });
  await vi.advanceTimersByTimeAsync(10);
  expect(out).toBe(false);

  store.startLoading('tasks');
  await vi.advanceTimersByTimeAsync(0);
  expect(out).toBe(true);
});

test('a connection that fails releases the shell at once, so the offline state is never held back', async () => {
  const { transport, store, controller } = parts();
  transport.failConnect = 'no daemon';
  let out = false;
  void whenReadsAreOut(controller, store, 50).then(() => {
    out = true;
  });
  void controller.start();
  await vi.advanceTimersByTimeAsync(1);
  expect(out).toBe(true);
  await controller.stop();
});

test('a daemon that never answers holds the shell for the cap and no longer', async () => {
  const { store, controller } = parts();
  let out = false;
  void whenReadsAreOut(controller, store, 50).then(() => {
    out = true;
  });
  await vi.advanceTimersByTimeAsync(49);
  expect(out).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  expect(out).toBe(true);
});

test('index.html paints the shell frame before any script runs, and only the frame', () => {
  const html = readFileSync(resolve(__dirname, '../index.html'), 'utf8');
  const root = /<div id="root">([\s\S]*?)<\/div>\s*<script/.exec(html)?.[1] ?? '';
  expect(root).toMatch(/class="boot-frame" aria-hidden="true"/);
  // No words: what a reader is told comes from React, once.
  expect(root.replace(/<[^>]+>/g, '').trim()).toBe('');
});

test('the frame takes the shell\u2019s own widths and grounds from the tokens', () => {
  const css = readFileSync(resolve(__dirname, 'styles/shell.css'), 'utf8');
  const frame = /\.boot-frame\s*\{([^}]*)\}/.exec(css)?.[1] ?? '';
  expect(frame).toMatch(/grid-template-columns:\s*var\(--sidebar-width\)/);
  expect(frame).toMatch(/var\(--topbar-height\)/);
  expect(frame).toMatch(/var\(--keystrip-height\)/);
  expect(css).toMatch(/\.boot-frame::before\s*\{[^}]*background:\s*var\(--bg-sidebar\)/);
});

test('main applies the stored theme before the frame paints', () => {
  const main = readFileSync(resolve(__dirname, 'main.tsx'), 'utf8');
  const apply = main.indexOf('applyTheme(currentTheme())');
  expect(apply).toBeGreaterThan(-1);
  expect(apply).toBeLessThan(main.indexOf('bootApp()'));
});
