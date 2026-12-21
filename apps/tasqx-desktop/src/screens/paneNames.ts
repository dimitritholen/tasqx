/** What the pane calls its items, so that every control has a name of its own (D329). */

const EXCERPT = 40;

/** The first line of a text, short enough to name a control by. */
export function excerpt(body: string): string {
  const line = body.trim().split('\n', 1)[0]!;
  return line.length > EXCERPT ? `${line.slice(0, EXCERPT).trimEnd()}…` : line;
}

/**
 * What to add to each name so that no two controls share one: nothing where
 * the excerpt is its own, else its detail (when it was written, its place).
 */
export function tellApart(items: { body: string; detail: string }[]): string[] {
  const names = items.map(({ body }) => excerpt(body));
  const twins = (at: number, all: string[]) => all.indexOf(all[at]!) !== all.lastIndexOf(all[at]!);
  const detailed = items.map(({ detail }, at) => (twins(at, names) ? `, ${detail}` : ''));
  const whole = names.map((name, at) => name + detailed[at]!);
  return detailed.map((extra, at) => (twins(at, whole) ? `${extra}, ${at + 1}` : extra));
}
