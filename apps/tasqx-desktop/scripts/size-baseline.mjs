// The desktop's size baseline (DESIGN.md D333): one row per function or file
// that is over a limit, with the size it has now. A row can go down or away,
// never up, and a function's row can move with it. The Rust twin is crates/tasqx-core/tests/support/size_baseline.rs.

const ROW = /^([^\t]+)\t(?:(file)\t(\d+)|(lines|params|depth)\t(\d+)\t([^\t]+))$/;

/** A size over a limit; no `name` for the file itself. */
export function row(path, kind, size, name = '') {
  return { key: `${path} ${kind} ${name}`.trimEnd(), path, kind, size, name };
}

/** Reads path, kind, size and name, a tab between them; `#` starts prose. */
export function parse(text) {
  const lines = text.split(/\r?\n/).filter((line) => line !== '' && !line.startsWith('#'));
  const rows = lines.map((line) => {
    const cells = ROW.exec(line);
    if (!cells) throw new Error(`size-baseline.txt: not a row: ${line}`);
    const [, path, file, fileSize, kind, size, name] = cells;
    return row(path, file ?? kind, Number(fileSize ?? size), name);
  });
  if (new Set(rows.map((r) => r.key)).size < rows.length) throw new Error('size-baseline.txt: a row is there twice');
  return rows;
}

/** The baseline text for `rows`, under the prose of `old`. */
export function render(old, rows) {
  const prose = old.split(/\r?\n/).filter((line) => line.startsWith('#'));
  const sorted = [...rows].sort((a, b) => (a.key < b.key ? -1 : 1));
  const lines = sorted.map((r) => `${r.path}\t${r.kind}\t${r.size}\t${r.name}`.trimEnd());
  return [...prose, ...lines, ''].join('\n');
}

/** Every way the baseline and the code disagree, and what to do about it. */
export function compare(baseline, measured) {
  const was = new Map(baseline.map((r) => [r.key, r]));
  const now = new Map(measured.map((r) => [r.key, r]));
  const moved = moves(baseline.filter((r) => !now.has(r.key)), measured.filter((r) => !was.has(r.key)));
  return [...new Set([...was.keys(), ...now.keys()])]
    .sort()
    .map((key) => problem(key, was.get(key) ?? moved.get(key), now.get(key)))
    .filter(Boolean);
}

/** Each new row that is a function from elsewhere, with the row it left; the
 *  rule is that of `moves` in the Rust twin. */
function moves(gone, added) {
  const moved = new Map();
  for (const r of added.filter((a) => a.kind !== 'file').sort((a, b) => b.size - a.size)) {
    const from = gone.findIndex((g) => g.kind === r.kind && ownName(g) === ownName(r) && g.size >= r.size);
    if (from >= 0) moved.set(r.key, gone.splice(from, 1)[0]);
  }
  return moved;
}

const ownName = (r) => r.name.replace(/^.*(::| > )/, '').replace(/ #\d+$/, '');

function problem(key, was, now) {
  const split = `split the ${(was ?? now).kind === 'file' ? 'file' : 'function'} on responsibility`;
  if (!was) return { lower: false, text: `${key}: ${now.size} is over the limit: ${split}` };
  if (!now) return { lower: true, text: `${key}: ${was.size} is no longer there: remove the row` };
  if (was.key !== key) return { lower: true, text: `${key}: ${now.size}, moved from ${was.path} ${was.name}: move the row` };
  if (now.size > was.size) return { lower: false, text: `${key}: grew from ${was.size} to ${now.size}: ${split}` };
  if (now.size < was.size) return { lower: true, text: `${key}: went from ${was.size} to ${now.size}: lower the number` };
  return null;
}
