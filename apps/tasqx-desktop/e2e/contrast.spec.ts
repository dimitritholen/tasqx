import { expect, test, scratchApp } from './harness';

/**
 * Contrast as Chromium paints it (D307): tokens.test.ts holds the declared
 * pairs, this holds the states a rule only reaches on screen, hover first.
 */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'A task to show', 'project:alpha');
});

/** WCAG contrast of two computed `rgb(...)` colours. */
function ratio(a: string, b: string): number {
  const lum = (rgb: string) => {
    const [r, g, bl] = (rgb.match(/\d+(\.\d+)?/g) ?? []).slice(0, 3).map((v) => {
      const c = Number(v) / 255;
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * bl!;
  };
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: the filter field keeps a 3:1 edge at rest and on hover`, async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
    await world.app.open(page, '#/tasks');
    const field = page.locator('.filter-field');
    await expect(field).toBeVisible();
    await page.mouse.move(0, 0);
    const edge = () =>
      field.evaluate((el) => {
        const style = getComputedStyle(el);
        return { border: style.borderTopColor, fill: style.backgroundColor };
      });
    const rest = await edge();
    expect(ratio(rest.border, rest.fill), `rest ${JSON.stringify(rest)}`).toBeGreaterThanOrEqual(3);
    await field.hover();
    const hover = await edge();
    expect(hover.border).not.toBe(rest.border);
    expect(ratio(hover.border, hover.fill), `hover ${JSON.stringify(hover)}`).toBeGreaterThanOrEqual(3);
  });
}
