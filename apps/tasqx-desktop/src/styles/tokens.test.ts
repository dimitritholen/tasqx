// jsdom computes no custom properties, so the stylesheet text is the contract
// (vite.config.ts sets test.css so ?raw returns the real file).
import css from './tokens.css?raw';
import base from './base.css?raw';
import chartsScreen from './charts.css?raw';
import dashboard from './dashboard.css?raw';
import marks from './marks.css?raw';
import viz from './viz.css?raw';
import components from './components.css?raw';
import inspector from './inspector.css?raw';
import pane from './pane.css?raw';
import lists from './pane-lists.css?raw';
import controls from './pane-controls.css?raw';
import palette from './palette.css?raw';
import shell from './shell.css?raw';
import rail from './rail.css?raw';
import keystrip from './keystrip.css?raw';
import { screens } from '../test/screenSheets';

/** Body of the first rule whose selector contains `header`, braces balanced. */
function body(source: string, header: string): string {
  const at = source.indexOf(header);
  expect(at, `no rule for ${header}`).toBeGreaterThanOrEqual(0);
  const open = source.indexOf('{', at);
  let depth = 0;
  for (let i = open; i < source.length; i++) {
    if (source[i] === '{') depth++;
    else if (source[i] === '}' && --depth === 0) return source.slice(open + 1, i);
  }
  throw new Error(`unbalanced braces after ${header}`);
}

function decls(block: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [, name, value] of block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    out[name!] = value!.trim();
  }
  return out;
}

/**
 * The colour tokens of the approved desktop design (task 102's system.html,
 * D307): slate is the dark theme, paper the light one. The dark values that
 * map onto a TUI role are D301's `slate` hex for hex.
 */
const SLATE = {
  '--bg-canvas': '#101B22',
  '--bg-sidebar': '#0B141A',
  '--bg-panel': '#14222A',
  '--bg-raised': '#1A2A33',
  '--bg-hover': '#172731',
  '--bg-input': '#0D171D',
  '--bg-selected': '#9CE7D4',
  '--bg-selected-context': '#1A353D',
  '--bg-keystrip': '#1D2C37',
  '--bg-accent': '#80E3CE',
  '--bg-warn-soft': '#3A2620',
  '--border-subtle': '#1F313B',
  '--border-strong': '#2C4350',
  '--border-control': '#6A8291',
  '--focus-ring': '#8EC5F2',
  '--text-primary': '#EBEFF0',
  '--text-muted': '#A7BAC5',
  '--text-accent': '#80E3CE',
  '--text-on-accent': '#0C2424',
  '--text-on-selected': '#0C2424',
  '--text-selected-context': '#C1E8E3',
  '--text-keystrip': '#D8E2E7',
  '--text-key': '#80E3CE',
  '--text-warn': '#FFB49A',
  '--text-blocked': '#F4CF82',
  '--viz-mint': '#80E3CE',
  '--viz-sky': '#8EC5F2',
  '--viz-amber': '#F4CF82',
  '--viz-lilac': '#C6B0F5',
  '--viz-salmon': '#FFB49A',
  '--viz-track': '#263944',
  '--viz-edge': '#6A8291',
  '--heat-0': '#1F313B',
  '--heat-1': '#2C5754',
  '--heat-2': '#408478',
  '--heat-3': '#5FB4A2',
  '--heat-4': '#80E3CE',
};

const PAPER: Record<keyof typeof SLATE, string> = {
  '--bg-canvas': '#F6F8F8',
  '--bg-sidebar': '#ECF1F1',
  '--bg-panel': '#FFFFFF',
  '--bg-raised': '#FFFFFF',
  '--bg-hover': '#E8EFEF',
  '--bg-input': '#FFFFFF',
  '--bg-selected': '#BDEDE1',
  '--bg-selected-context': '#E1F4EF',
  '--bg-keystrip': '#E3EAEC',
  '--bg-accent': '#17806D',
  '--bg-warn-soft': '#FBE9E2',
  '--border-subtle': '#DCE4E6',
  '--border-strong': '#BFCDD1',
  '--border-control': '#748891',
  '--focus-ring': '#1F5FA8',
  '--text-primary': '#101B22',
  '--text-muted': '#4A5D68',
  '--text-accent': '#0F6B5B',
  '--text-on-accent': '#FFFFFF',
  '--text-on-selected': '#0C2424',
  '--text-selected-context': '#1D4A44',
  '--text-keystrip': '#2A3A44',
  '--text-key': '#0F6B5B',
  '--text-warn': '#A13D1C',
  '--text-blocked': '#7A5300',
  '--viz-mint': '#17806D',
  '--viz-sky': '#2A69AC',
  '--viz-amber': '#9A6A00',
  '--viz-lilac': '#6A4FBD',
  '--viz-salmon': '#C0502C',
  '--viz-track': '#D5DFE2',
  '--viz-edge': '#748891',
  '--heat-0': '#E6EDEE',
  '--heat-1': '#B4D8CF',
  '--heat-2': '#7DBBAD',
  '--heat-3': '#45998A',
  '--heat-4': '#17806D',
};

const DARK_RULE = 'html[data-theme="dark"]';
const LIGHT_RULE = 'html[data-theme="light"]';

function theme(rule: string): Record<string, string> {
  return decls(body(css, rule));
}

test('slate (dark) defines every colour token exactly', () => {
  expect(theme(DARK_RULE)).toMatchObject(SLATE);
});

test('paper (light) defines every colour token exactly', () => {
  expect(theme(LIGHT_RULE)).toMatchObject(PAPER);
});

test('the two themes name the same tokens', () => {
  expect(Object.keys(theme(LIGHT_RULE)).sort()).toEqual(Object.keys(theme(DARK_RULE)).sort());
});

test('data-theme="system" follows prefers-color-scheme', () => {
  // System shares the dark rule and is overridden inside the light media query.
  expect(body(css, DARK_RULE)).toBe(body(css, 'html[data-theme="system"]'));
  const media = body(css, '@media (prefers-color-scheme: light)');
  expect(decls(body(media, 'html[data-theme="system"]'))).toEqual(theme(LIGHT_RULE));
});

// --- Contrast ------------------------------------------------------------

function luminance(hex: string): number {
  const channel = (at: number) => {
    const c = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** WCAG 2.x contrast ratio of two #RRGGBB colours. */
function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

/** Every text pair the design system declares (system.html, "Text contrast"). */
const TEXT_PAIRS: [string, string][] = [
  ['--text-primary', '--bg-canvas'],
  ['--text-primary', '--bg-panel'],
  ['--text-primary', '--bg-sidebar'],
  ['--text-primary', '--bg-raised'],
  ['--text-primary', '--bg-hover'],
  ['--text-primary', '--bg-input'],
  ['--text-muted', '--bg-canvas'],
  ['--text-muted', '--bg-panel'],
  ['--text-muted', '--bg-sidebar'],
  ['--text-muted', '--bg-raised'],
  ['--text-muted', '--bg-hover'],
  ['--text-muted', '--bg-input'],
  ['--text-accent', '--bg-canvas'],
  ['--text-accent', '--bg-panel'],
  ['--text-accent', '--bg-sidebar'],
  ['--text-on-accent', '--bg-accent'],
  ['--text-on-selected', '--bg-selected'],
  ['--text-selected-context', '--bg-selected-context'],
  ['--text-keystrip', '--bg-keystrip'],
  ['--text-key', '--bg-keystrip'],
  ['--text-warn', '--bg-canvas'],
  ['--text-warn', '--bg-panel'],
  ['--text-warn', '--bg-warn-soft'],
  ['--text-primary', '--bg-warn-soft'],
  ['--text-blocked', '--bg-canvas'],
  ['--text-blocked', '--bg-panel'],
  ['--text-warn', '--bg-keystrip'],
  ['--text-muted', '--bg-keystrip'],
  ['--text-accent', '--bg-selected-context'],
  ['--text-blocked', '--bg-warn-soft'],
];

/** Control boundaries, the focus ring and data marks: non-text, 3:1. */
const BOUNDARY_PAIRS: [string, string][] = [
  ['--border-control', '--bg-canvas'],
  ['--border-control', '--bg-panel'],
  ['--border-control', '--bg-input'],
  ['--border-control', '--bg-sidebar'],
  // Hover strengthens a control's edge, never weakens it (D307, Codex round 1).
  ['--border-control-hover', '--bg-input'],
  ['--border-control-hover', '--bg-canvas'],
  ['--border-control-hover', '--bg-panel'],
  ['--border-control-hover', '--bg-hover'],
  ['--focus-ring', '--bg-canvas'],
  ['--focus-ring', '--bg-panel'],
  ['--focus-ring', '--bg-sidebar'],
  ['--viz-edge', '--bg-panel'],
  ['--bg-accent', '--bg-canvas'],
];

describe.each([
  ['slate', DARK_RULE],
  ['paper', LIGHT_RULE],
])('%s contrast', (_name, rule) => {
  const tokens = theme(rule);
  test.each(TEXT_PAIRS)('%s on %s reads at 4.5:1 or better', (fg, bg) => {
    expect(contrast(tokens[fg]!, tokens[bg]!)).toBeGreaterThanOrEqual(4.5);
  });
  test.each(BOUNDARY_PAIRS)('%s against %s stands out at 3:1 or better', (fg, bg) => {
    expect(contrast(tokens[fg]!, tokens[bg]!)).toBeGreaterThanOrEqual(3);
  });
  test('a hovered control edge is at least as strong as a resting one', () => {
    expect(contrast(tokens['--border-control-hover']!, tokens['--bg-input']!)).toBeGreaterThan(
      contrast(tokens['--border-control']!, tokens['--bg-input']!),
    );
  });
});

// The selected row is told apart from the panel at 3:1, each theme by its own
// indicator: the band in slate, the edge marker in paper, which the row paints.
test('slate tells the selected row by its band', () => {
  const tokens = theme(DARK_RULE);
  expect(contrast(tokens['--bg-selected']!, tokens['--bg-panel']!)).toBeGreaterThanOrEqual(3);
});

test('paper tells the selected row by its edge marker, and the row paints both', () => {
  const tokens = theme(LIGHT_RULE);
  expect(contrast(tokens['--text-on-selected']!, tokens['--bg-panel']!)).toBeGreaterThanOrEqual(3);
  const row = body(screens, ".task-row[aria-selected='true'] {");
  expect(row).toMatch(/background:\s*var\(--bg-selected\);/);
  expect(row).toMatch(/box-shadow:\s*inset 4px 0 0 var\(--text-on-selected\);/);
});

test('no hover rule weakens a control border to a decorative one', () => {
  const sheets = [screens, components, palette, shell, base, inspector, pane, lists, controls, chartsScreen, dashboard, marks, viz];
  for (const sheet of sheets) {
    for (const [, selector, block] of sheet.matchAll(/([^{}]*:hover[^{}]*)\{([^}]*)\}/g)) {
      expect(block, selector?.trim()).not.toMatch(/border-color:\s*var\(--border-(strong|subtle)\)/);
    }
  }
});

test('each step of the activity scale is stronger than the one before, in both themes (D328)', () => {
  for (const rule of [DARK_RULE, LIGHT_RULE]) {
    const tokens = theme(rule);
    const steps = [0, 1, 2, 3, 4].map((step) => contrast(tokens[`--heat-${step}`]!, tokens['--bg-panel']!));
    expect(steps).toEqual([...steps].sort((a, b) => a - b));
    expect(steps[4]).toBeGreaterThanOrEqual(3);
  }
});

test('the contrast formula agrees with the design system table', () => {
  // system.html: text.primary on bg.canvas is 15.09:1 in slate, 16.39:1 in paper.
  expect(contrast(SLATE['--text-primary'], SLATE['--bg-canvas'])).toBeCloseTo(15.09, 1);
  expect(contrast(PAPER['--text-primary'], PAPER['--bg-canvas'])).toBeCloseTo(16.39, 1);
  expect(contrast(PAPER['--border-control'], PAPER['--bg-sidebar'])).toBeCloseTo(3.25, 1);
});

// --- Scale ---------------------------------------------------------------

test('type, spacing, radii, rows and shell metrics are on the documented scale', () => {
  expect(decls(body(css, ':root'))).toMatchObject({
    '--fs-label': '11px',
    '--fs-meta': '12px',
    '--fs-body': '13px',
    '--fs-lead': '14px',
    '--fs-title': '16px',
    '--fs-pane-title': '17px',
    '--fs-figure': '26px',
    '--space-1': '4px',
    '--space-2': '8px',
    '--space-3': '12px',
    '--space-4': '16px',
    '--space-5': '20px',
    '--space-6': '24px',
    '--space-8': '32px',
    '--space-12': '48px',
    '--radius-chip': '4px',
    '--radius-control': '6px',
    '--radius-panel': '8px',
    '--radius-overlay': '12px',
    '--row-comfortable': '36px',
    '--row-compact': '30px',
    '--topbar-height': '52px',
    '--keystrip-height': '28px',
    '--sidebar-width': '220px',
    '--sidebar-rail-width': '56px',
    '--pane-width': '384px',
    '--pane-width-narrow': '340px',
    '--focus-width': '2px',
    '--focus-offset': '2px',
  });
});

test('two system font stacks, no bundled font', () => {
  const root = decls(body(css, ':root'));
  expect(root['--font-ui']).toMatch(/^"Segoe UI Variable Text", "Segoe UI", -apple-system/);
  expect(root['--font-mono']).toMatch(/^"Cascadia Mono", "SF Mono", "JetBrains Mono", ui-monospace, Consolas, monospace$/);
});

test('the unrestyled screens read the new palette through the old names', () => {
  // Graph and Charts read --color-* at run time; until their waves land, each
  // old name is an alias of a design token, never a colour of its own.
  for (const [name, value] of Object.entries(decls(body(css, ':root')))) {
    if (name.startsWith('--color-') || name.startsWith('--status-')) expect(value, name).toMatch(/^var\(--[\w-]+\)$/);
  }
});

test.each([
  ['base.css', base],
  ['components.css', components],
  ['palette.css', palette],
  ['shell.css', shell],
  ['rail.css', rail],
  ['keystrip.css', keystrip],
  ['screens/*.css', screens],
  ['charts.css', chartsScreen],
  ['dashboard.css', dashboard],
  ['marks.css', marks],
  ['viz.css', viz],
])('%s names tokens, never a colour of its own', (_file, source) => {
  const code = source.replace(/\/\*[\s\S]*?\*\//g, '');
  expect(code).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  expect(code).not.toMatch(/\brgba?\(|\bhsla?\(/);
});
