/** A filter value as the grammar takes it (`GRAMMAR` in core's filter/grammar.rs): quoted unless it is a plain word, with a backslash before a quote or a backslash. */
const quoted = (value: string): string => (/^[\w./-]+$/.test(value) ? value : `"${value.replace(/["\\]/g, '\\$&')}"`);

/** The one way a screen asks for a project's tasks, whatever it is called (D328). */
export const projectFilter = (name: string): string => `project:${quoted(name)}`;

/** `filter`, and of what it matches only what `term` does. The brackets keep an `or` in it whole. */
export const narrowed = (filter: string, term: string): string => (filter.trim() === '' ? term : `(${filter}) ${term}`);

/** `filter`, and of what it matches only the tasks with `title` in their title. */
export const withTitle = (filter: string, title: string): string => narrowed(filter, `title:${quoted(title)}`);
