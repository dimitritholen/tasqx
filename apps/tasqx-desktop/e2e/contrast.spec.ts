import type { Page } from '@playwright/test';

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
  // A day for each step of the heat map: 1–2 done, 3–4, 5–6 and 7 or more.
  let id = 4;
  for (const [day, finished] of [[5, 1], [6, 3], [7, 5], [8, 7]] as const) {
    for (let n = 0; n < finished; n += 1) {
      seed.cliAt(day, 'add', `Finished ${day} days ago`, 'project:alpha');
      seed.cliAt(day, 'done', String((id += 1)));
    }
  }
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

/** What a mark and the ground under it look like, every opacity up to the page counted in. */
type Paint = { fill: string; stroke: string; outline: string; ground: string };

/** Every element `selector` matches, on the nearest opaque ground above it, once no colour is halfway its fade (#304). */
async function paints(page: Page, selector: string): Promise<Paint[]> {
  await page.waitForFunction(() => !document.getAnimations().some((one) => one instanceof CSSTransition));
  return page.locator(selector).evaluateAll((all) => {
    const parse = (value: string) => (value.match(/\d+(\.\d+)?/g) ?? ['0', '0', '0', '0']).map(Number);
    const filled = (el: Element) => parse(getComputedStyle(el).backgroundColor)[3] !== 0;
    /** `rgb` drawn in `el` with `alpha`, as it comes out under the opacity of `el` and of all it is in. */
    const seen = (el: Element, rgb: number[], alpha: number): number[] => {
      const share = alpha * Number(getComputedStyle(el).opacity);
      const up = el.parentElement;
      if (up === null) return rgb;
      if (!filled(up)) return seen(up, rgb, share);
      const under = parse(getComputedStyle(up).backgroundColor);
      return seen(up, under.slice(0, 3).map((v, at) => rgb[at]! * share + v * (1 - share)), 1);
    };
    const css = (rgb: number[]) => `rgb(${rgb.join(', ')})`;
    return all.map((el) => {
      const style = getComputedStyle(el);
      let on = el.parentElement!;
      while (!filled(on)) on = on.parentElement!;
      const ground = css(seen(on, parse(getComputedStyle(on).backgroundColor), 1));
      const paint = (value: string, part = '1') => {
        if (!value.startsWith('rgb')) return ground;
        const [r, g, b, a = 1] = parse(value);
        return css(seen(el, [r!, g!, b!], a * Number(part)));
      };
      // A line under a pixel wide is no edge, whatever its colour.
      const line = (value: string, width: string, part?: string) => (Number.parseFloat(width) >= 1 ? paint(value, part) : ground);
      return {
        fill: paint(style.fill, style.fillOpacity),
        stroke: line(style.stroke, style.strokeWidth, style.strokeOpacity),
        outline: style.outlineStyle === 'none' ? ground : line(style.outlineColor, style.outlineWidth),
        ground,
      };
    });
  });
}

type Mark = [selector: string, by: 'fill' | 'stroke' | 'outline'];

/** Each mark is there, and every one of it is 3:1 on what it is drawn on. */
async function readable(page: Page, marks: Mark[]): Promise<void> {
  for (const [selector, by] of marks) {
    const seen = await paints(page, selector);
    expect(seen.length, `${selector} is on the screen`).toBeGreaterThan(0);
    for (const one of seen) expect(ratio(one[by], one.ground), `${selector} ${JSON.stringify(one)}`).toBeGreaterThanOrEqual(3);
  }
}

const MARKS: Record<string, Mark[]> = {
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
    ...['1', '2', '3', '4'].map((step): Mark => [`.viz-square[data-heat='${step}']`, 'stroke']),
    ['.meter-track', 'stroke'],
    ['.meter-fill', 'fill'],
    ['.spark-point', 'stroke'],
  ],
};

/** Marks on Charts that lie over the drawing: each is read against every fill beside it as well. */
const OVER: [...Mark, over: string][] = [
  ['.viz-scope', 'stroke', '.viz-scope-area'],
  ['.viz-mint', 'stroke', '.viz-scope-area'],
  ['.viz-mint', 'stroke', '.viz-done-area'],
  ['.meter-fill', 'fill', '.meter-track'],
  ['.viz-square', 'stroke', '.viz-cell'],
];

for (const theme of ['dark', 'light'] as const) {
  test(`${theme}: every mark a chart is read by is drawn at 3:1 on its panel, blends included`, async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
    for (const [address, marks] of Object.entries(MARKS)) {
      await world.app.open(page, address);
      await expect(page.getByRole('slider')).toHaveCount(address === '#/charts' ? 2 : 1);
      await readable(page, marks);
    }
    for (const [mark, by, over] of OVER) {
      const [marks, grounds] = await Promise.all([paints(page, mark), paints(page, over)]);
      expect(grounds.length, over).toBeGreaterThan(0);
      for (const one of marks) for (const { fill } of grounds) expect(ratio(one[by], fill), `${mark} on ${over}`).toBeGreaterThanOrEqual(3);
    }
  });

  test(`${theme}: the focus and the chosen point of a chart are drawn at 3:1`, async ({ page }) => {
    await page.addInitScript((value) => localStorage.setItem('tasqx.desktop.theme', value), theme);
    await world.app.open(page, '#/charts');
    for (const [name, chosen] of [[/^Burn-up/, '.viz-cross'], [/^Done per day/, '.viz-cell-on']] as const) {
      const chart = page.getByRole('slider', { name });
      await chart.focus();
      await page.keyboard.press('ArrowLeft');
      await expect(chart.locator('.viz-tip')).toBeVisible();
      await readable(page, [[chosen, 'stroke'], ['.viz-plot:focus-visible', 'outline']]);
    }
  });
}
