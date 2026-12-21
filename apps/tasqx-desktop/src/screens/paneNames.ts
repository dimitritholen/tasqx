/** What the pane calls its items, so that every control has a name of its own (D329). */

const EXCERPT = 40;

/** The first line of a text, short enough to name a control by. */
export function excerpt(body: string): string {
  const line = body.trim().split('\n', 1)[0]!;
  return line.length > EXCERPT ? `${line.slice(0, EXCERPT).trimEnd()}…` : line;
}

export interface Named {
  body: string;
  /** Tells two of them apart in words, if it can: when each was written. */
  detail?: string;
  id: string;
}

/**
 * What to add to each name so that no two controls share one: nothing where
 * the excerpt is its own, else its detail, else the end of its id. Never its
 * place in the list, which is another item's after the next refresh.
 */
export function tellApart(items: Named[]): string[] {
  const twins = (at: number, all: string[]) => all.indexOf(all[at]!) !== all.lastIndexOf(all[at]!);
  const names = items.map(({ body }) => excerpt(body));
  const extras = items.map(({ detail }, at) => (detail !== undefined && twins(at, names) ? `, ${detail}` : ''));
  const whole = names.map((name, at) => name + extras[at]!);
  return items.map(({ id }, at) => (twins(at, whole) ? `${extras[at]!}, ${id.slice(-8)}` : extras[at]!));
}
