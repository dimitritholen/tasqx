import { expect, test, scratchApp } from './harness';

/**
 * Contrast as Chromium paints it (D307): tokens.test.ts holds the declared
 * pairs, this holds the states a rule only reaches on screen, hover first.
 */

const world = scratchApp((seed) => {
  seed.cli('init', 'alpha');
  seed.cli('add', 'A task to show', 'project:alpha', 'est:8h'); // #1
  seed.cli('add', 'Waits for it', 'project:alpha'); // #2
  seed.cli('dep', '2', '1');
  seed.cliAt(3, 'add', 'Finished before', 'project:alpha'); // #3
  seed.cliAt(2, 'done', '3');
  seed.cli('add', 'Finished today', 'project:alpha'); // #4
  seed.cli('done', '4');
  seed.cli('start', '1');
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

/** What a mark is painted as over the panel, its own and its parents' opacity counted in. */
type Paint = { fill: string; stroke: string; ground: string };

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: every mark a chart is read by is drawn at 3:1 on its panel, blends included`, async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
    const paint = (selector: string) =>
      page
        .locator(selector)
        .first()
        .evaluate((el): Paint => {
          const parse = (value: string) => (value.match(/\d+(\.\d+)?/g) ?? ['0', '0', '0', '0']).map(Number);
          let ground = 'rgb(0, 0, 0)';
          for (let up: Element | null = el; up !== null; up = up.parentElement) {
            const own = getComputedStyle(up).backgroundColor;
            if (up !== el && own !== '' && (parse(own)[3] ?? 1) === 1) {
              ground = own;
              break;
            }
          }
          const style = getComputedStyle(el);
          const blend = (value: string, part: string) => {
            if (!value.startsWith('rgb')) return ground;
            const [r, g, b, a = 1] = parse(value);
            const alpha = a * Number(part) * Number(style.opacity);
            const under = parse(ground);
            return `rgb(${[r!, g!, b!].map((v, at) => v * alpha + under[at]! * (1 - alpha)).join(', ')})`;
          };
          return { fill: blend(style.fill, style.fillOpacity), stroke: blend(style.stroke, style.strokeOpacity), ground };
        });
    const marks: Record<string, [selector: string, by: 'fill' | 'stroke'][]> = {
      '#/dashboard': [
        ['.viz-column:not(.viz-column-today)', 'fill'],
        ['.viz-column-today', 'stroke'],
        ['.viz-average', 'stroke'],
        ['.spark-line', 'stroke'],
        ['.spark-column:not(.spark-column-now)', 'fill'],
        ['.spark-column-now', 'stroke'],
        ['.load-free', 'fill'],
        ['.load-blocked', 'fill'],
      ],
      '#/charts': [
        ['.viz-scope', 'stroke'],
        ['.viz-mint', 'stroke'],
        ['.viz-dot-scope', 'fill'],
        ['.viz-dot-mint', 'fill'],
        ['.viz-square', 'stroke'],
        ['.meter-track', 'stroke'],
        ['.meter-fill', 'fill'],
        ['.spark-point', 'stroke'],
      ],
    };
    for (const [address, list] of Object.entries(marks)) {
      await world.app.open(page, address);
      await expect(page.getByRole('slider').first()).toBeVisible();
      for (const [selector, by] of list) {
        const seen = await paint(selector);
        expect(ratio(seen[by], seen.ground), `${address} ${selector} ${JSON.stringify(seen)}`).toBeGreaterThanOrEqual(3);
      }
    }
    // The meter's fill is read against its own track, and a heat step by its edge on the empty cell.
    const [fill, track, square, cell] = await Promise.all(['.meter-fill', '.meter-track', '.viz-square', '.viz-cell'].map(paint));
    expect(ratio(fill!.fill, track!.fill), 'meter on its track').toBeGreaterThanOrEqual(3);
    expect(ratio(square!.stroke, cell!.fill), 'heat step on its cell').toBeGreaterThanOrEqual(3);
  });
}
