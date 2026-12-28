/** A filter value as the grammar takes it (`GRAMMAR` in core's filter/grammar.rs): quoted unless it is a plain word, with a backslash before a quote or a backslash. */
const quoted = (value: string): string => (/^[\w./-]+$/.test(value) ? value : `"${value.replace(/["\\]/g, '\\$&')}"`);

/** The one way a screen asks for a project's tasks, whatever it is called (D328). */
export const projectFilter = (name: string): string => `project:${quoted(name)}`;

/** `filter`, and of what it matches only what `term` does. The brackets keep an `or` in it whole. */
export const narrowed = (filter: string, term: string): string => (filter.trim() === '' ? term : `(${filter}) ${term}`);

/** The tasks with `text` in their title, whatever it says: in quotes alone `due.before:today` is still a filter. */
const inTitle = (text: string): string => `title:${quoted(text)}`;

/** The tasks with each word of `text` in their title; nothing when it has none. */
export const titleFilter = (text: string): string => wordsOf(text).map(inTitle).join(' ');

export const wordsOf = (text: string): string[] => text.split(/\s+/).filter((word) => word !== '');

/** `filter`, and of what it matches only the tasks with `title` in their title. */
export const withTitle = (filter: string, title: string): string => narrowed(filter, inTitle(title));
