import base from './base.css?raw';
import chartsScreen from './charts.css?raw';
import dashboard from './dashboard.css?raw';
import marks from './marks.css?raw';
import viz from './viz.css?raw';
import components from './components.css?raw';
import keystrip from './keystrip.css?raw';
import head from './inspector.css?raw';
import pane from './pane.css?raw';
import lists from './pane-lists.css?raw';
import controls from './pane-controls.css?raw';
import shell from './shell.css?raw';
import { screens } from '../test/screenSheets';

/** The task pane's styles are four files: its frame, its sections, their lists and their controls. */
const inspector = pane + lists + controls + head;

/** The dashboard's and the Charts screen's sheets (D328). */
const charts = viz + marks + dashboard + chartsScreen;

test('body sits on the canvas and uses the UI font at body size', () => {
  expect(base).toMatch(/body\s*\{[^}]*background:\s*var\(--color-canvas\)/);
  expect(base).toMatch(/body\s*\{[^}]*color:\s*var\(--color-text\)/);
  expect(base).toMatch(/body\s*\{[^}]*font-family:\s*var\(--font-ui\)/);
  expect(base).toMatch(/body\s*\{[^}]*font-size:\s*var\(--text-body\)/);
});

test('keyboard focus is a 2px focus.ring outline with 2px offset, never the accent (D307)', () => {
  expect(base).toMatch(
    /\*:focus-visible\s*\{[^}]*outline:\s*var\(--focus-width\) solid var\(--focus-ring\)[^}]*outline-offset:\s*var\(--focus-offset\)/,
  );
  // Focus and selection must read apart: nothing draws focus in the accent.
  for (const sheet of [base, charts, components, inspector, keystrip, screens, shell]) expect(sheet).not.toMatch(/outline:[^;]*--(?:color|bg|text)-accent/);
});

test('the app root never scrolls horizontally', () => {
  expect(base).toMatch(/\.app-root\s*\{[^}]*overflow-x:\s*hidden/);
});

test('reduced motion disables transitions and animations', () => {
  const at = base.indexOf('@media (prefers-reduced-motion: reduce)');
  expect(at).toBeGreaterThanOrEqual(0);
  const block = base.slice(at, base.indexOf('\n}', at));
  expect(block).toMatch(/transition-duration:\s*0\.01ms\s*!important/);
  expect(block).toMatch(/animation-duration:\s*0\.01ms\s*!important/);
});

test.each(['.btn', '.icon-btn'])('%s styles hover, pressed, disabled and focus', (control) => {
  for (const state of [':hover', ':active', ':disabled', ':focus-visible']) {
    expect(components).toContain(`${control}${state}`);
  }
});

test('nav items and palette options style hover, pressed, selected and focus', () => {
  for (const state of [':hover', ':active', ':focus-visible', "[aria-current='page']"]) {
    expect(shell).toContain(`.nav-item${state}`);
  }
  expect(shell).toContain(".palette-option[aria-selected='true']");
  expect(shell).toContain('.palette-option:hover');
});

test.each(['.item-btn', '.check-box', '.pane-link-open', '.pane-menu-item'])('%s in the task pane styles hover and pressed (D329)', (control) => {
  expect(inspector).toMatch(new RegExp(`\\${control}:active`));
  expect(inspector).toMatch(new RegExp(`(\\${control}|\\.pane-link):hover`));
});

test('the task pane cannot be scrolled sideways by focus, and drops key chips before it overflows (D329)', () => {
  expect(inspector).toMatch(/\.inspector:has\(> \.task-pane\)\s*\{[^}]*overflow:\s*clip/);
  expect(inspector).toMatch(/@container \(max-width: 380px\)\s*\{\s*\.pane-actions \.kbd/);
});

test('pills carry one class per status token', () => {
  for (const status of ['pending', 'active', 'done', 'blocked', 'overdue', 'backlog', 'waiting', 'warning']) {
    expect(components).toContain(`.pill-${status}`);
    expect(components).toContain(`var(--status-${status})`);
  }
});

test.each(['.task-row', '.card', '.project-row'])('%s styles hover, pressed and focus', (row) => {
  for (const state of [':hover', ':active']) {
    expect(screens).toContain(`${row}${state}`);
  }
});

test('the selected row is marked, not merely focused', () => {
  expect(screens).toContain(".task-row[aria-selected='true']");
  expect(screens).toContain('.task-row:focus-visible');
  expect(screens).toContain('.card:focus-visible');
});

test('the table scrolls inside its pane and the title column truncates', () => {
  expect(screens).toMatch(/\.table-pane\s*\{[^}]*overflow:\s*auto/);
  expect(screens).toMatch(/\.cell-title\s*\{[^}]*text-overflow:\s*ellipsis/);
});

test('an annotation body wraps as it was written and is never markup', () => {
  expect(screens).toMatch(/\.note-body\s*\{[^}]*white-space:\s*pre-wrap/);
});

test('the skeleton shimmer stops under prefers-reduced-motion', () => {
  expect(components).toMatch(/\.skeleton\s*\{[^}]*animation:\s*skeleton-shimmer/);
  const at = components.indexOf('@media (prefers-reduced-motion: reduce)');
  expect(at).toBeGreaterThanOrEqual(0);
  expect(components.slice(at)).toMatch(/\.skeleton\s*\{[^}]*animation:\s*none/);
});

test('every length on a screen sits on the 4px grid', () => {
  // Hairlines and the 2px accent marker are the only sub-grid lengths there are.
  const lengths = ((screens + charts).match(/\d+px/g) ?? []).map((value) => Number.parseInt(value, 10)).filter((px) => px > 2);
  expect(lengths.length).toBeGreaterThan(0);
  for (const px of lengths) expect(px % 4).toBe(0);
});

test('the task table never scrolls sideways: no minimum width, a floor on the title, columns that drop (D307)', () => {
  // At 1280px the old 720px grid scrolled the Blockers column away; now the container decides.
  expect(screens).not.toMatch(/\.task-table[^{]*\{[^}]*min-width:\s*[1-9]/);
  expect(screens).toMatch(/\.task-table\s*\{[^}]*--cols:[^;]*minmax\(var\(--title-min\), 1fr\)/);
  expect(screens).toMatch(/\.task-table-wrap\s*\{[^}]*container-type:\s*inline-size/);
  for (const [width, dropped] of [['760', 'cell-tags'], ['640', 'cell-proj'], ['520', 'gauge']] as const) {
    const blocks = screens.split(`@container (max-width: ${width}px)`).slice(1);
    expect(blocks.some((block) => block.slice(0, 400).includes('.task-table') && block.slice(0, 400).includes(dropped))).toBe(true);
  }
});

test('a check marker keeps its size beside a long check', () => {
  expect(inspector).toMatch(/\.check-box\s*\{[^}]*flex:\s*none/);
});

test('a stat label wraps rather than truncating, and the tiles stack before they get narrow (D307)', () => {
  const label = /\.card-label\s*\{([^}]*)\}/.exec(screens)?.[1] ?? '';
  expect(label).not.toMatch(/text-overflow|white-space:\s*nowrap/);
  const at = screens.indexOf('@container (max-width: 900px)');
  expect(screens.slice(at, at + 200)).toMatch(/\.card-row\s*\{[^}]*repeat\(3/);
});
