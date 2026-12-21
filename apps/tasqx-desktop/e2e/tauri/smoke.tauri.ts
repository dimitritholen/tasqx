import { expect } from '@playwright/test';
import { platform } from 'node:process';

import { launch, test, until } from './native';
import { press, windowOf } from './nativeWindow';

/**
 * Launches the real Tasqx Desktop binary through tauri-driver and checks that
 * it dials the scratch daemon it is pointed at and shows that daemon's task.
 * The Playwright suite proves the screens; this proves the host: the Rust
 * transport, the pipe or socket, and the window the frontend runs in.
 */

const TITLE = 'Seen from the scratch daemon';

test('the real app launches against a scratch daemon, shows its task and closes at once', async ({ native }) => {
  native.daemon.cli(['add', TITLE]);
  await native.daemon.start();
  const app = await launch(native);
  const shown = async () => ((await app.run<string>('return document.body.innerText;')).includes(TITLE) ? true : null);
  await until('the daemon task on the dashboard', shown, app.left(30_000));

  if (platform !== 'win32') return;
  const window = windowOf(native.driver!);
  press(window, 'close');
  await expect.poll(window.runs, { message: 'nothing is typed, so nothing is asked', timeout: 10_000 }).toBe(false);
});
