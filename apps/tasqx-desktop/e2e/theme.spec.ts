import { expect, scratchApp, test } from './harness';

/** The theme at the start of the app (#304): a person who chose one sees no other on the way to it. */

const world = scratchApp((seed) => seed.cli('add', 'A task to show'));

for (const [chosen, system] of [['light', 'dark'], ['dark', 'light'], ['system', 'light']] as const) {
  test(`${chosen} on a ${system} system is the only ground there is from the first frame on`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: system });
    await page.addInitScript((value) => {
      localStorage.setItem('tasqx.desktop.theme', value);
      const grounds: string[] = [];
      Object.assign(window, { grounds });
      const look = () => {
        const ground = document.body && getComputedStyle(document.documentElement).colorScheme + getComputedStyle(document.body).backgroundColor;
        if (ground && grounds.at(-1) !== ground) grounds.push(ground);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    }, chosen);
    await world.app.open(page);
    await expect(page.getByRole('row').filter({ hasText: 'A task to show' })).toBeVisible();
    const grounds = await page.evaluate(() => (window as unknown as { grounds: string[] }).grounds);
    expect(grounds).toHaveLength(1);
    expect(grounds[0]).toMatch(chosen === 'dark' ? /^dark/ : /^light/);
  });
}
