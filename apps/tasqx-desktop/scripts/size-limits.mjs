// `npm run lint`'s second half (DESIGN.md D333): no function or file of the
// desktop outgrows its limit, and what already did can only shrink. The Rust
// under src-tauri/ is held by crates/tasqx-core/tests/size_limits.rs.
//
//   npm run lint:size              check against size-baseline.txt
//   npm run lint:size -- --lower   lower its numbers, unless something grew
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { Linter } from 'eslint';
import { builtinRules } from 'eslint/use-at-your-own-risk';
import tseslint from 'typescript-eslint';
import { compare, parse, render, row } from './size-baseline.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const IGNORED = ['dist', 'node_modules', 'src-tauri', 'test-results'];
const SCRIPT = /\.[mc]?[jt]sx?$/;
const CSS_LINES = 400;

const isTest = (path) => /^(e2e|src\/test)\/|\.(test|spec)\.[^/]+$/.test(path);

/** Each limit as ESLint's own rule. A component's JSX is markup, a line per
 *  element or prop, so a `.tsx` function gets 60 lines where plain code gets
 *  Rust's 40. */
const limits = (path) => ({
  'max-lines': isTest(path) ? 400 : 300,
  'max-lines-per-function': {
    max: path.endsWith('x') ? 60 : 40,
    skipBlankLines: true,
    skipComments: true,
    IIFEs: true,
  },
  'max-params': 4,
  'max-depth': 3,
});

/** Where each rule's report holds the measured size. */
const MEASURED = {
  'max-lines': ['file', 'actual'],
  'max-lines-per-function': ['lines', 'lineCount'],
  'max-params': ['params', 'count'],
  'max-depth': ['depth', 'depth'],
};

/** Everything over a limit in one script's `text`; `path` picks the limits. */
export function measureScript(path, text) {
  const functions = [];
  const found = [];
  let read = false;
  const rules = {
    // `*`, because `:function` leaves out an overload, which has parameters too.
    functions: { create: () => ({ Program: () => (read = true), '*': (node) => isFunction(node) && functions.push(node) }) },
  };
  for (const [id, [kind, field]] of Object.entries(MEASURED)) {
    rules[id] = listening(id, ({ node, data }) => found.push({ kind, size: data[field], node }));
  }
  const messages = new Linter({ cwd: ROOT }).verify(text, config(path, rules), join(ROOT, path));
  if (!read) throw new Error(`${path}: ${messages[0]?.message ?? 'not read'}`);

  const names = numbered(functions);
  const rows = found.filter((f) => !(f.kind === 'lines' && isTest(path) && isGroup(f.node)));
  return deepestOnly(
    rows.map(({ kind, size, node }) => row(path, kind, size, kind === 'file' ? '' : names.get(functionAround(inMethod(node))))),
  );
}

/** ESLint's rule `id`, handing over the report a message is made from: its
 *  data has the number, where the message mixes it with the function's name. */
function listening(id, report) {
  const rule = builtinRules.get(id);
  const create = (context) => rule.create(Object.create(context, { report: { value: report } }));
  return { meta: rule.meta, create };
}

function config(path, rules) {
  const on = Object.entries(limits(path)).map(([id, option]) => [`size/${id}`, ['error', option]]);
  return {
    files: ['**/*.{ts,tsx,mts,cts,js,jsx,mjs,cjs}'],
    languageOptions: { parser: tseslint.parser },
    // A comment cannot switch a limit off.
    linterOptions: { noInlineConfig: true },
    plugins: { size: { rules } },
    rules: { 'size/functions': 'error', ...Object.fromEntries(on) },
  };
}

const isFunction = (node) => /Function/.test(node.type) && 'params' in node;

/** ESLint reports a method's length on the property that holds it. */
const inMethod = (node) => (node.value && isFunction(node.value) ? node.value : node);

function functionAround(node) {
  let at = node;
  while (at && !isFunction(at)) at = at.parent;
  return at;
}

/** Each function's name in the file; the second of a name ends in ` #2`. */
function numbered(functions) {
  const seen = new Map();
  const names = new Map([[null, 'module']]);
  for (const node of functions) {
    const name = pathTo(node);
    seen.set(name, (seen.get(name) ?? 0) + 1);
    names.set(node, seen.get(name) > 1 ? `${name} #${seen.get(name)}` : name);
  }
  return names;
}

function pathTo(node) {
  const outer = functionAround(node.parent);
  return (outer ? `${pathTo(outer)} > ` : '') + label(node).replace(/\s+/g, ' ');
}

/** What a reader calls the function: its own name, the name it is bound to,
 *  or the call it is handed to, with the title a test has. */
function label(node) {
  const { parent } = node;
  const named = node.id ?? parent.id ?? parent.key ?? (parent.type === 'JSXAttribute' && parent.name);
  if (named) return String(named.name ?? named.value ?? 'computed');
  if (!isArgument(node)) return 'anonymous';
  const title = parent.arguments[0].value;
  const callee = calleeNames(parent.callee).join('.');
  return typeof title === 'string' ? `${callee}(${title})` : callee;
}

const isArgument = (node) => node.parent.type === 'CallExpression' && node.parent.callee !== node;

/** `describe.each(rows)('x', ..)` is `['describe', 'each']`. */
function calleeNames(callee) {
  if (callee.type === 'CallExpression') return calleeNames(callee.callee);
  if (callee.type === 'TaggedTemplateExpression') return calleeNames(callee.tag);
  if (callee.type === 'MemberExpression') return [...calleeNames(callee.object), callee.property.name ?? 'computed'];
  return [callee.name ?? 'call'];
}

/** A callback of `describe` or `test.describe` groups tests as `mod tests`
 *  does; each test in it is measured. */
function isGroup(node) {
  if (!isArgument(node)) return false;
  const [first, second] = calleeNames(node.parent.callee);
  return first === 'describe' || (first === 'test' && second === 'describe');
}

/** ESLint reports every block that is too deep; a function has one depth. */
function deepestOnly(rows) {
  const deepest = new Map();
  for (const r of rows) {
    if (r.size > (deepest.get(r.key)?.size ?? 0)) deepest.set(r.key, r);
  }
  return [...deepest.values()];
}

export function measureCss(path, text) {
  const lines = text.replace(/(\r\n|\r|\n)$/, '').split(/\r\n|\r|\n/).length;
  return lines > CSS_LINES ? [row(path, 'file', lines)] : [];
}

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    if (e.name.startsWith('.') || (dir === ROOT && IGNORED.includes(e.name))) return [];
    return e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)];
  });
}

function measureFile(file) {
  const path = relative(ROOT, file).replaceAll('\\', '/');
  if (path.endsWith('.css')) return measureCss(path, readFileSync(file, 'utf8'));
  return SCRIPT.test(path) ? measureScript(path, readFileSync(file, 'utf8')) : [];
}

/** Whether to write the measured sizes: asked for, and all of them lower. */
export const mayLower = (args, problems) => args.includes('--lower') && problems.every((p) => p.lower);

function main() {
  const file = join(ROOT, 'size-baseline.txt');
  const text = readFileSync(file, 'utf8');
  const measured = files(ROOT).flatMap(measureFile);
  const problems = compare(parse(text), measured);
  if (mayLower(process.argv, problems)) return writeFileSync(file, render(text, measured));
  if (problems.length === 0) return;
  const head = 'size-baseline.txt and the code disagree (DESIGN.md D333):';
  const how = 'Once nothing grew, npm run lint:size -- --lower lowers the numbers and moves the rows';
  process.stderr.write([head, ...problems.map((p) => `  ${p.text}`), how, ''].join('\n'));
  process.exitCode = 1;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
