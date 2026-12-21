// @vitest-environment node
import { expect, test } from 'vitest';
import { compare, parse, render, row } from './size-baseline.mjs';
import { mayLower, measureCss, measureScript } from './size-limits.mjs';

const fn = (head, lines) => `${head} {\n${'  step();\n'.repeat(lines)}}`;
const measure = (path, text) =>
  measureScript(path, text).map(({ kind, size, name }) => [kind, size, name].join(' ').trim());

// ESLint counts the signature and the closing brace too, so 38 makes 40.
test.each([
  ['src/a.ts', 38],
  ['src/a.tsx', 58],
])('a function in %s passes at its limit and fails one line over', (path, body) => {
  expect(measure(path, fn('function f()', body))).toEqual([]);
  expect(measure(path, fn('function f()', body + 1))).toEqual([`lines ${body + 3} f`]);
  expect(measure(path, fn('function f()', body).replace('{', '{\n\n  // note'))).toEqual([]);
});

test.each([
  ['src/a.ts', 300],
  ['src/a.test.ts', 400],
  ['src/test/a.ts', 400],
  ['e2e/a.ts', 400],
])('a file at %s passes at its limit and fails one line over', (path, limit) => {
  expect(measure(path, 'a;\n'.repeat(limit))).toEqual([]);
  expect(measure(path, 'a;\n'.repeat(limit) + 'a;')).toEqual([`file ${limit + 1}`]);
});

test.each(['\n', '\r\n', '\r'])('a stylesheet with %j line ends passes at 400 lines and fails one over', (end) => {
  expect(measureCss('a.css', `a {}${end}`.repeat(400))).toEqual([]);
  expect(measureCss('a.css', `a {}${end}`.repeat(401))).toEqual([row('a.css', 'file', 401)]);
});

test('a fifth parameter and a fourth level fail, and no comment switches that off', () => {
  const nested = (inner) => `function f(a, b, c, d) { if (a) { for (;;) { while (b) { ${inner} } } } }`;
  expect(measure('src/a.ts', nested(''))).toEqual([]);
  const twice = nested('if (c) {} if (d) { if (a) {} }');
  expect(measure('src/a.ts', `/* eslint-disable */ ${twice}`)).toEqual(['depth 5 f']);
  expect(measure('src/a.ts', 'const f = (a, b, c, d, e) => a;')).toEqual(['params 5 f']);
});

test('a size is the measured one, whatever number the name holds', () => {
  const method = (params, lines) => `class X { ${fn(`["(1). Maximum allowed is 2."](${params})`, lines)} }`;
  expect(measure('src/a.ts', method('a, b, c, d, e, f', 50))).toEqual([
    'lines 52 (1). Maximum allowed is 2.',
    'params 6 (1). Maximum allowed is 2.',
  ]);
});

test('a function is named by its binding, its call or its title', () => {
  const long = (head) => fn(head, 60);
  const text = `
    const Row = ${long('() =>')};
    const o = { ${long('go()')} };
    function Screen() { useEffect(${long('() =>')}); useEffect(${long('() =>')}); }`;
  const names = measureScript('src/a.ts', text).map((r) => r.name);
  expect(names).toEqual(['Row', 'go', 'Screen', 'Screen > useEffect', 'Screen > useEffect #2']);
});

test('an overload has a name, so its row can be read back', () => {
  const text = 'function f(a: A, b: B, c: C, d: D, e: E): void;\nfunction f(...all: A[]) {}';
  const rows = measureScript('src/a.ts', text);
  expect(rows.map((r) => r.name)).toEqual(['f']);
  expect(parse(render('', rows))).toEqual(rows);
});

test('a describe callback only groups in a test file; everything else is measured', () => {
  const long = fn('() =>', 60);
  const names = (path, text) => measureScript(path, text).map((r) => r.name);
  for (const call of ['describe', 'describe.each([1])', 'test.describe']) {
    const text = `${call}('list', () => { test('sorts', ${long}); });`;
    expect(names('src/a.test.ts', text), call).toHaveLength(1);
    expect(names('src/a.ts', text), call).toHaveLength(2);
  }
  const text = `${fn('function describeReport()', 60)}
    const describe = ${long};
    obj.describe(${long});
    (${long})();`;
  const all = ['describeReport', 'describe', 'obj.describe', 'anonymous'];
  expect(names('src/a.test.ts', text)).toEqual(all);
  expect(names('src/a.ts', text)).toEqual(all);
});

const texts = (baseline, now) => compare(parse(baseline), now).map((p) => p.text);

test('a new, a grown, a shrunken and a gone row each say what to do', () => {
  const now = (size) => [row('a.ts', 'lines', size, 'f')];
  const baseline = '# prose\na.ts\tlines\t50\tf\n';
  expect(texts(baseline, now(50))).toEqual([]);
  expect(texts('', now(50))).toEqual(['a.ts lines f: 50 is over the limit: split the function on responsibility']);
  expect(texts(baseline, now(51))).toEqual(['a.ts lines f: grew from 50 to 51: split the function on responsibility']);
  expect(texts(baseline, now(49))).toEqual(['a.ts lines f: went from 50 to 49: lower the number']);
  expect(texts(baseline, [])).toEqual(['a.ts lines f: 50 is no longer there: remove the row']);
});

test('lowering is refused while anything grew or is new', () => {
  const baseline = parse('a.ts\tlines\t50\tf\n');
  const may = (args, ...now) => mayLower(args, compare(baseline, now));
  expect(may(['--lower'], row('a.ts', 'lines', 45, 'f'))).toBe(true);
  expect(may([], row('a.ts', 'lines', 45, 'f'))).toBe(false);
  expect(may(['--lower'], row('a.ts', 'lines', 51, 'f'))).toBe(false);
  expect(may(['--lower'], row('a.ts', 'lines', 45, 'f'), row('a.ts', 'lines', 45, 'g'))).toBe(false);
});

test('a function moves with its row, one for one, and may not grow', () => {
  const may = (was, ...now) => mayLower(['--lower'], compare(was, now));
  const f = (path, size, name = 'f') => row(path, 'lines', size, name);
  const was = [f('a.ts', 50, 'List > f #2')];
  expect(compare(was, [f('b.ts', 50)]).map((p) => p.text)).toEqual([
    'a.ts lines List > f #2: 50 is no longer there: remove the row',
    'b.ts lines f: 50, moved from a.ts List > f #2: move the row',
  ]);
  expect(may(was, f('b.ts', 50))).toBe(true);
  expect(may(was, f('b.ts', 51))).toBe(false);
  expect(may(was, f('b.ts', 50, 'g'))).toBe(false);
  expect(may(was, f('b.ts', 45), f('c.ts', 45))).toBe(false);
  const two = [f('a.ts', 50), f('a.ts', 60, 'g > f')];
  expect(may(two, two[0], f('b.ts', 60))).toBe(true);
  expect(may(two, two[0], f('b.ts', 61))).toBe(false);
  expect(may(two, f('b.ts', 45), f('c.ts', 60))).toBe(true);
  expect(may([row('a.ts', 'file', 500)], row('b.ts', 'file', 450))).toBe(false);
});

test('a baseline reads back as written, and a broken one is refused', () => {
  const text = '# prose\nsrc/with spaces.css\tfile\t500\nsrc/with spaces.ts\tlines\t50\ttest(it has 3)\n';
  expect(render(text, parse(text))).toBe(text);
  for (const broken of ['<<<<<<< HEAD', 'a.ts\tlines\tmany\tf', 'a.ts\tlines\t50', 'a\tfile\t1\na\tfile\t1']) {
    expect(() => parse(broken), broken).toThrow();
  }
});
