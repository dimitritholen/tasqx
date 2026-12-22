import { expect } from '@playwright/test';
import { platform } from 'node:process';

import { cutAtTheFloor } from '../cutAtTheFloor';
import { launch, test, until } from './native';
import { resize, windowOf } from './nativeWindow';

/** The real window at the smallest size a person can give it, where WebView2 draws a scrollbar that Chromium's headless build does not. */

test.skip(platform !== 'win32', 'the window is sized through the Windows API');

test('at its smallest, 640x480, the window shows every rail icon and key whole, with a task running', async ({ native }) => {
  native.daemon.cli(['add', 'Ship the pricing page']);
  native.daemon.cli(['start', '1']);
  await native.daemon.start();
  const app = await launch(native);
  resize(windowOf(native.driver!), 640, 480);
  await expect.poll(() => app.run('return [innerWidth, innerHeight];')).toEqual([640, 480]);
  await app.run("location.hash = '#/tasks';");
  const running = async () => ((await app.run<boolean>(`return document.querySelector('.running-card') !== null && document.querySelector('.keystrip-key') !== null;`)) ? true : null);
  await until('the running card', running, app.left(15_000));
  expect(await app.run(`return (${cutAtTheFloor.toString()})();`)).toEqual({ cut: [], scrolls: 0 });
});
